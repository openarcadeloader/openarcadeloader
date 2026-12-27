// Readable native NPC head geometry, fitted as a prior; no recovered hero mesh data.
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

public static partial class MonsterEyeRebuild
{
    public sealed class NativeHead
    {
        public List<double[]> V = new List<double[]>();
        public List<int> T = new List<int>();
        public double[] Min, Max;
        // Gaussian displacement field tends to identity away from semantic anchors.
        public double WarpRadius = 0.8, WarpRegularization = 1e-5;
        sealed class Node
        {
            public double[] Lo, Hi;
            public Node A, B;
            public int[] Faces;
        }
        sealed class Edge
        {
            public int A, B, Mid;
            public List<int> Opp = new List<int>();
        }
        Node tree;
        static long Key(int a, int b) { return ((long)Math.Min(a, b) << 32) | (uint)Math.Max(a, b); }
        static bool Finite(double[] p) { return p != null && p.Length == 3 && p.All(x => !double.IsNaN(x) && !double.IsInfinity(x)); }

        public static NativeHead Load(string datafolder, int meshid) { return new NativeHead(datafolder, meshid); }
        public NativeHead(string datafolder, int meshid)
        {
            if (meshid != 27 && meshid != 32) throw new ArgumentException("native head: mesh must be 27 or 32");
            var file = SerializedFile.Read(Path.Combine(datafolder, "sharedassets31.assets"));
            var source = SkinMesh.Read(file.Objects.Single(o => o.PathId == meshid && o.ClassId == MeshClass).Data);
            int count = source.V.Count;
            var parent = Enumerable.Range(0, count).ToArray();
            Func<int, int> root = null;
            root = a => parent[a] == a ? a : parent[a] = root(parent[a]);
            for (int i = 0; i < source.Tris.Count; i += 3)
                for (int k = 1; k < 3; k++) parent[root(source.Tris[i + k])] = root(source.Tris[i]);
            var chosen = (meshid == 27 ? new[] { 1403, 1620 } : new[] { 834 }).Select(root).ToArray();
            double ex = meshid == 27 ? 0.040923 : 0.038710;
            double ey = meshid == 27 ? -0.059274 : -0.079032;
            double ez = meshid == 27 ? 1.600809 : 1.581551;
            var map = Enumerable.Repeat(-1, count).ToArray();
            // Weld position-identical UV seams, including the female's mirrored centreline.
            for (int i = 0; i < count; i++) if (chosen.Contains(root(i)))
            {
                var p = source.V[i];
                var q = new[] { p[0] / (2 * ex), (p[2] - ez) / (2 * ex), 0.35 - (p[1] - ey) / (2 * ex) };
                int old = V.FindIndex(v => Dot(Sub(v, q), Sub(v, q)) < 1e-10);
                map[i] = old < 0 ? V.Count : old;
                if (old < 0) V.Add(q);
            }
            var seen = new HashSet<string>();
            for (int i = 0; i < source.Tris.Count; i += 3)
            {
                var raw = source.Tris.Skip(i).Take(3).ToArray();
                if (raw.Any(v => map[v] < 0)) continue;
                var t = raw.Select(v => map[v]).ToArray();
                if (t.Distinct().Count() != 3 || Len(Cross(Sub(V[t[1]], V[t[0]]), Sub(V[t[2]], V[t[0]]))) < 1e-10) continue;
                string key = string.Join(",", t.OrderBy(v => v));
                if (!seen.Add(key)) continue;
                // The axis change has positive determinant. Confirm each source triangle
                // against authored outward vertex normals before subdivision preserves it.
                var n = new double[3];
                foreach (int v in raw) n = Add(n, source.N[v]);
                n = new[] { n[0], n[2], -n[1] };
                if (Dot(Cross(Sub(V[t[1]], V[t[0]]), Sub(V[t[2]], V[t[0]])), n) < 0)
                { int swap = t[1]; t[1] = t[2]; t[2] = swap; }
                T.AddRange(t);
            }
            if (V.Count == 0 || T.Count == 0) throw new InvalidDataException("native head: empty component");
            Subdivide(); Subdivide(); Rebuild();
        }

        void Subdivide()
        {
            var edges = new Dictionary<long, Edge>();
            var neighbours = Enumerable.Range(0, V.Count).Select(i => new HashSet<int>()).ToArray();
            for (int i = 0; i < T.Count; i += 3) for (int k = 0; k < 3; k++)
            {
                int a = T[i + k], b = T[i + (k + 1) % 3], c = T[i + (k + 2) % 3];
                long key = Key(a, b); Edge e;
                if (!edges.TryGetValue(key, out e)) edges[key] = e = new Edge { A = a, B = b };
                e.Opp.Add(c); neighbours[a].Add(b); neighbours[b].Add(a);
            }
            var boundary = Enumerable.Range(0, V.Count).Select(i => new HashSet<int>()).ToArray();
            foreach (var e in edges.Values.Where(e => e.Opp.Count == 1))
            { boundary[e.A].Add(e.B); boundary[e.B].Add(e.A); }
            var next = new List<double[]>();
            for (int i = 0; i < V.Count; i++)
            {
                var p = new double[3];
                if (boundary[i].Count == 2)
                { p = Scale(V[i], 0.75); foreach (int j in boundary[i]) p = Add(p, Scale(V[j], 0.125)); }
                else if (boundary[i].Count != 0 || neighbours[i].Count < 3) p = (double[])V[i].Clone();
                else
                {
                    int n = neighbours[i].Count;
                    double beta = (0.625 - Math.Pow(0.375 + 0.25 * Math.Cos(2 * Math.PI / n), 2)) / n;
                    p = Scale(V[i], 1 - n * beta);
                    foreach (int j in neighbours[i]) p = Add(p, Scale(V[j], beta));
                }
                next.Add(p);
            }
            foreach (var e in edges.Values)
            {
                var p = Scale(Add(V[e.A], V[e.B]), e.Opp.Count == 2 ? 0.375 : 0.5);
                if (e.Opp.Count == 2) foreach (int j in e.Opp) p = Add(p, Scale(V[j], 0.125));
                e.Mid = next.Count; next.Add(p);
            }
            var tris = new List<int>();
            for (int i = 0; i < T.Count; i += 3)
            {
                int a = T[i], b = T[i + 1], c = T[i + 2];
                int ab = edges[Key(a, b)].Mid, bc = edges[Key(b, c)].Mid, ca = edges[Key(c, a)].Mid;
                tris.AddRange(new[] { a, ab, ca, b, bc, ab, c, ca, bc, ab, bc, ca });
            }
            V = next; T = tris;
        }

        public void Warp(List<double[]> source, List<double[]> target)
        {
            if (source == null || target == null || source.Count != target.Count || source.Any(p => !Finite(p)) || target.Any(p => !Finite(p)))
                throw new ArgumentException("native head: invalid warp anchors");
            int n = source.Count; if (n == 0) return;
            if (WarpRadius <= 0 || WarpRegularization <= 0) throw new ArgumentException("native head: invalid warp regularization");
            Func<double[], double[], double> kernel = (a, b) => { var d = Sub(a, b); return Math.Exp(-Dot(d, d) / (2 * WarpRadius * WarpRadius)); };
            var weights = new double[3][];
            for (int axis = 0; axis < 3; axis++)
            {
                var system = new double[n, n + 1];
                for (int i = 0; i < n; i++)
                {
                    for (int j = 0; j < n; j++) system[i, j] = kernel(source[i], source[j]) + (i == j ? WarpRegularization : 0);
                    system[i, n] = target[i][axis] - source[i][axis];
                }
                weights[axis] = Solve(system, n);
            }
            V = V.Select(p => {
                var q = (double[])p.Clone();
                for (int i = 0; i < n; i++) { double k = kernel(p, source[i]); for (int a = 0; a < 3; a++) q[a] += k * weights[a][i]; }
                return q;
            }).ToList();
            Rebuild();
        }

        public void Rebuild()
        {
            if (V.Any(p => !Finite(p))) throw new InvalidDataException("native head: nonfinite vertex");
            Min = Enumerable.Range(0, 3).Select(a => V.Min(p => p[a])).ToArray();
            Max = Enumerable.Range(0, 3).Select(a => V.Max(p => p[a])).ToArray();
            tree = Build(Enumerable.Range(0, T.Count / 3).ToArray());
        }
        Node Build(int[] faces)
        {
            var ids = faces.SelectMany(f => new[] { T[3 * f], T[3 * f + 1], T[3 * f + 2] }).Distinct().ToArray();
            var node = new Node { Lo = Enumerable.Range(0, 3).Select(a => ids.Min(i => V[i][a])).ToArray(), Hi = Enumerable.Range(0, 3).Select(a => ids.Max(i => V[i][a])).ToArray() };
            if (faces.Length <= 12) { node.Faces = faces; return node; }
            int axis = Enumerable.Range(0, 3).OrderByDescending(a => node.Hi[a] - node.Lo[a]).First();
            var order = faces.OrderBy(f => V[T[3 * f]][axis] + V[T[3 * f + 1]][axis] + V[T[3 * f + 2]][axis]).ToArray();
            int half = faces.Length / 2;
            node.A = Build(order.Take(half).ToArray()); node.B = Build(order.Skip(half).ToArray()); return node;
        }
        static bool Box(Node node, double[] o, double[] d, out double enter, out double exit)
        {
            enter = 0; exit = double.PositiveInfinity;
            for (int a = 0; a < 3; a++)
            {
                if (Math.Abs(d[a]) < 1e-14) { if (o[a] < node.Lo[a] - 1e-9 || o[a] > node.Hi[a] + 1e-9) return false; continue; }
                double x = (node.Lo[a] - o[a]) / d[a], y = (node.Hi[a] - o[a]) / d[a];
                enter = Math.Max(enter, Math.Min(x, y)); exit = Math.Min(exit, Math.Max(x, y));
                if (exit + 1e-10 < enter) return false;
            }
            return exit > 1e-8;
        }
        double Hit(int face, double[] o, double[] d)
        {
            var a = V[T[3 * face]]; var e1 = Sub(V[T[3 * face + 1]], a); var e2 = Sub(V[T[3 * face + 2]], a);
            var p = Cross(d, e2); double det = Dot(e1, p);
            if (Math.Abs(det) < 1e-12) return double.NaN;
            var s = Sub(o, a); double u = Dot(s, p) / det;
            if (u < -1e-9 || u > 1 + 1e-9) return double.NaN;
            var q = Cross(s, e1); double v = Dot(d, q) / det;
            if (v < -1e-9 || u + v > 1 + 1e-9) return double.NaN;
            double t = Dot(e2, q) / det; return t > 1e-8 ? t : double.NaN;
        }
        void Query(Node node, double[] o, double[] d, bool farthest, ref double best)
        {
            double enter, exit;
            if (!Box(node, o, d, out enter, out exit) || (farthest ? exit < best : enter > best)) return;
            if (node.Faces != null)
            {
                foreach (int face in node.Faces) { double t = Hit(face, o, d); if (!double.IsNaN(t) && (farthest ? t > best : t < best)) best = t; }
                return;
            }
            Query(node.A, o, d, farthest, ref best); Query(node.B, o, d, farthest, ref best);
        }
        // Returns the positive ray parameter t (distance only when direction is normalized).
        public double Ray(double[] origin, double[] direction, bool farthest = false)
        {
            if (!Finite(origin) || !Finite(direction) || Dot(direction, direction) < 1e-20) return double.NaN;
            double best = farthest ? double.NegativeInfinity : double.PositiveInfinity;
            Query(tree, origin, direction, farthest, ref best);
            return double.IsInfinity(best) ? double.NaN : best;
        }
        public double[] Front(double x, double y)
        {
            if (x < Min[0] || x > Max[0] || y < Min[1] || y > Max[1]) return null;
            double z = Max[2] + 1, t = Ray(new[] { x, y, z }, new[] { 0.0, 0.0, -1.0 });
            return double.IsNaN(t) ? null : new[] { x, y, z - t };
        }
    }
}
