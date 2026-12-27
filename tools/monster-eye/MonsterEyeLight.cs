// Chinatown's lost lightmaps (level25's street, level26's square: sharedassets26/27, encrypted)
// baked again. Without them the scenery took the scene's near-white ambient light, meant for the
// moving objects only, and the sun without a shadow: a street about twice too bright and flat; on
// the cabinet it lies in the houses' shade under a bright sky.
//
// The scenes are readable: each renderer keeps its lightmap's index and place, its mesh the second
// UV set. For each texel: the sun (shadow rays) and the sky (rays over the hemisphere; what they
// hit gives a little light back). A mesh without a second UV set (the road: Unity's own plane;
// the street's house 3house_02) samples one point of the map: its renderer gets a copy of it with
// one (`SecondUv`). The small ones, and lost meshes, get one texel of an added map, their own
// surface's mean light.
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading.Tasks;

public static partial class MonsterEyeRebuild
{
    const int LightSize = 1024, FlatSize = 128;
    /// The maps hold up to 8 * alpha times the texture (RGBM, a fixed alpha).
    const int LightAlpha = 160;

    /// A scene to bake: the light of the open sky and of the sun on a white surface (set after the
    /// cabinet video 2, 877 s: the road in shade, the right-hand house fronts and pavement in the
    /// sun); `Lift`: the sun's height, times the scene light's. At its own 29 degrees it reaches
    /// only the top metre of the street's houses, on the cabinet the pavement below them.
    sealed class LightScene { public string Level; public double Sky, Sun, Bounce, Lift; }

    static readonly LightScene[] LightScenes =
    {
        new LightScene { Level = "level25", Sky = 0.65, Sun = 4.2, Bounce = 0.3, Lift = 1.5 },
        new LightScene { Level = "level26", Sky = 1.1, Sun = 3.4, Bounce = 0.3, Lift = 1 },
    };

    /// Triangles in a bounding volume tree.
    sealed class LightTree
    {
        public readonly List<float> Tri = new List<float>(); // 9 a triangle
        public readonly List<bool> Leaf = new List<bool>();  // foliage: lets half of the light through
        int[] order;
        readonly List<float> box = new List<float>();        // 6 a node
        readonly List<int> link = new List<int>();           // 2 a node: first, count (leaf) or right child, 0
        float[] tri, bounds; int[] nodes; bool[] foliage;

        public void Build()
        {
            tri = Tri.ToArray(); foliage = Leaf.ToArray();
            order = Enumerable.Range(0, tri.Length / 9).ToArray();
            var mid = new float[3][];
            for (int a = 0; a < 3; a++)
                mid[a] = Enumerable.Range(0, order.Length).Select(t => tri[9 * t + a] + tri[9 * t + 3 + a] + tri[9 * t + 6 + a]).ToArray();
            if (order.Length > 0) Node(0, order.Length, mid);
            bounds = box.ToArray(); nodes = link.ToArray();
        }

        void Node(int first, int count, float[][] mid)
        {
            int at = link.Count / 2;
            var lo = new[] { 1e30f, 1e30f, 1e30f }; var hi = new[] { -1e30f, -1e30f, -1e30f };
            var ml = new[] { 1e30f, 1e30f, 1e30f }; var mh = new[] { -1e30f, -1e30f, -1e30f };
            for (int i = first; i < first + count; i++)
                for (int a = 0; a < 3; a++)
                {
                    for (int k = 0; k < 3; k++) { float v = tri[9 * order[i] + 3 * k + a]; lo[a] = Math.Min(lo[a], v); hi[a] = Math.Max(hi[a], v); }
                    float m = mid[a][order[i]]; ml[a] = Math.Min(ml[a], m); mh[a] = Math.Max(mh[a], m);
                }
            box.AddRange(lo); box.AddRange(hi); link.Add(first); link.Add(count);
            int axis = mh[0] - ml[0] > mh[1] - ml[1] ? (mh[0] - ml[0] > mh[2] - ml[2] ? 0 : 2) : (mh[1] - ml[1] > mh[2] - ml[2] ? 1 : 2);
            if (count <= 4 || mh[axis] - ml[axis] < 1e-5f) return;
            Array.Sort(order, first, count, Comparer<int>.Create((x, y) => mid[axis][x].CompareTo(mid[axis][y])));
            int half = count / 2;
            Node(first, half, mid);
            link[2 * at] = link.Count / 2; link[2 * at + 1] = 0;
            Node(first + half, count - half, mid);
        }

        /// Whether something stands on the ray within `far`; `salt` decides for the leaves.
        public bool Hit(double ox, double oy, double oz, double dx, double dy, double dz, double far, int salt, int[] stack)
        {
            if (nodes.Length == 0) return false;
            double ix = 1 / (Math.Abs(dx) < 1e-9 ? 1e-9 : dx), iy = 1 / (Math.Abs(dy) < 1e-9 ? 1e-9 : dy), iz = 1 / (Math.Abs(dz) < 1e-9 ? 1e-9 : dz);
            int top = 0; stack[top++] = 0;
            while (top > 0)
            {
                int n = stack[--top], b = 6 * n;
                double x0 = (bounds[b] - ox) * ix, x1 = (bounds[b + 3] - ox) * ix, y0 = (bounds[b + 1] - oy) * iy, y1 = (bounds[b + 4] - oy) * iy, z0 = (bounds[b + 2] - oz) * iz, z1 = (bounds[b + 5] - oz) * iz;
                double near = Math.Max(Math.Max(Math.Min(x0, x1), Math.Min(y0, y1)), Math.Max(Math.Min(z0, z1), 0));
                double end = Math.Min(Math.Min(Math.Max(x0, x1), Math.Max(y0, y1)), Math.Min(Math.Max(z0, z1), far));
                if (near > end) continue;
                int count = nodes[2 * n + 1];
                if (count == 0) { stack[top++] = nodes[2 * n]; stack[top++] = n + 1; continue; }
                for (int i = nodes[2 * n]; i < nodes[2 * n] + count; i++)
                {
                    int t = 9 * order[i];
                    double ax = tri[t], ay = tri[t + 1], az = tri[t + 2];
                    double ex = tri[t + 3] - ax, ey = tri[t + 4] - ay, ez = tri[t + 5] - az, fx = tri[t + 6] - ax, fy = tri[t + 7] - ay, fz = tri[t + 8] - az;
                    double px = dy * fz - dz * fy, py = dz * fx - dx * fz, pz = dx * fy - dy * fx, det = ex * px + ey * py + ez * pz;
                    if (Math.Abs(det) < 1e-12) continue;
                    double inv = 1 / det, sx = ox - ax, sy = oy - ay, sz = oz - az, u = (sx * px + sy * py + sz * pz) * inv;
                    if (u < 0 || u > 1) continue;
                    double qx = sy * ez - sz * ey, qy = sz * ex - sx * ez, qz = sx * ey - sy * ex, v = (dx * qx + dy * qy + dz * qz) * inv;
                    if (v < 0 || u + v > 1) continue;
                    double d = (fx * qx + fy * qy + fz * qz) * inv;
                    if (d <= 1e-4 || d >= far) continue;
                    if (foliage[order[i]] && ((order[i] * 7919 + salt * 104729) & 64) != 0) continue;
                    return true;
                }
            }
            return false;
        }
    }

    sealed class LightMesh { public float[] Pos, Normal, Uv2; public int[] Tris; public byte[] Data; public long Id; public bool Layers; }

    static LightMesh ReadLightMesh(byte[] d)
    {
        int at = 4 + (BitConverter.ToInt32(d, 0) + 3) / 4 * 4;
        int subs = BitConverter.ToInt32(d, at), subAt = at + 4; at += 4 + subs * 44;
        for (int i = 0; i < 4; i++) { if (BitConverter.ToInt32(d, at) != 0) return null; at += 4; }
        at += 4 + BitConverter.ToInt32(d, at) * 64;
        at += 4 + BitConverter.ToInt32(d, at) * 4;
        at += 12;
        if (d[at - 8] != 0) return null; // compressed
        int ib = BitConverter.ToInt32(d, at), ibAt = at + 4; at += 4 + (ib + 3) / 4 * 4;
        at += 4 + BitConverter.ToInt32(d, at) * 32;
        int vertices = BitConverter.ToInt32(d, at + 4); at += 8;
        int channels = BitConverter.ToInt32(d, at); at += 4;
        int chAt = at; at += 4 * channels;
        int streams = BitConverter.ToInt32(d, at); at += 4;
        int stAt = at; at += 12 * streams;
        int dataAt = at + 4;
        Func<int, int, float[]> read = (c, size) =>
        {
            if (c >= channels || d[chAt + 4 * c + 3] < size || d[chAt + 4 * c + 2] != 0) return null;
            int s = d[chAt + 4 * c], from = dataAt + BitConverter.ToInt32(d, stAt + 12 * s + 4) + d[chAt + 4 * c + 1], stride = d[stAt + 12 * s + 8];
            var r = new float[size * vertices];
            for (int v = 0; v < vertices; v++)
                for (int k = 0; k < size; k++) r[size * v + k] = BitConverter.ToSingle(d, from + v * stride + 4 * k);
            return r;
        };
        var m = new LightMesh { Pos = read(0, 3), Normal = read(1, 3), Uv2 = read(4, 2) };
        if (m.Pos == null || m.Normal == null) return null;
        var tris = new List<int>();
        for (int s = 0; s < subs; s++)
        {
            int first = BitConverter.ToInt32(d, subAt + 44 * s), n = BitConverter.ToInt32(d, subAt + 44 * s + 4), strip = BitConverter.ToInt32(d, subAt + 44 * s + 8);
            n = Math.Min(n, (ib - first) / 2);
            Func<int, int> ix = i => BitConverter.ToUInt16(d, ibAt + first + 2 * i);
            for (int i = 0; i + 2 < n; i += strip == 1 ? 1 : 3)
            {
                int a = ix(i), b = ix(i + 1), c = ix(i + 2);
                if (a == b || b == c || a == c || a >= vertices || b >= vertices || c >= vertices) continue;
                tris.Add(a); if (strip == 1 && (i & 1) == 1) { tris.Add(c); tris.Add(b); } else { tris.Add(b); tris.Add(c); }
            }
        }
        m.Tris = tris.ToArray();
        return m;
    }

    /// A copy of a mesh with a second UV set: its first one (`same`: Unity's plane), or six views of
    /// it, one a side, three by two in the square. Vertices two sides share are doubled.
    static byte[] SecondUv(byte[] d, bool same)
    {
        int at = 4 + (BitConverter.ToInt32(d, 0) + 3) / 4 * 4;
        int subs = BitConverter.ToInt32(d, at), subAt = at + 4; at += 4 + subs * 44 + 16;
        at += 4 + BitConverter.ToInt32(d, at) * 64;
        at += 4 + BitConverter.ToInt32(d, at) * 4;
        at += 12;
        int ib = BitConverter.ToInt32(d, at), ibHead = at, ibAt = at + 4; at += 4 + (ib + 3) / 4 * 4;
        int skinHead = at; at += 4 + BitConverter.ToInt32(d, at) * 32;
        int vertexHead = at, vertices = BitConverter.ToInt32(d, at + 4), channels = BitConverter.ToInt32(d, at + 8), chAt = at + 12;
        at = chAt + 4 * channels;
        int streams = BitConverter.ToInt32(d, at), stAt = at + 4; at = stAt + 12 * streams;
        int size = BitConverter.ToInt32(d, at), dataAt = at + 4, tail = dataAt + (size + 3) / 4 * 4, stride = d[stAt + 8];
        // one stream of floats, no second set, no bones, triangle lists
        if (channels < 6 || d[chAt + 4 * 4 + 3] != 0 || BitConverter.ToInt32(d, skinHead) != 0 || size != stride * vertices || d[chAt + 3] != 3 || d[chAt + 4 * 3 + 3] != 2) return null;
        for (int s = 0; s < subs; s++) if (BitConverter.ToInt32(d, subAt + 44 * s + 8) != 0) return null;
        // right after the first set, before the tangents: Unity goes by its own order, not by the
        // offsets (after them it read the tangents: one light for the whole road)
        int place = d[chAt + 4 * 3 + 1] + 8;
        Func<int, int, int, float> value = (c, v, k) => BitConverter.ToSingle(d, dataAt + v * stride + d[chAt + 4 * c + 1] + 4 * k);
        var lo = new float[3]; var hi = new float[3];
        for (int k = 0; k < 3; k++)
        {
            lo[k] = Enumerable.Range(0, vertices).Min(v => value(0, v, k));
            hi[k] = Math.Max(lo[k] + 1e-3f, Enumerable.Range(0, vertices).Max(v => value(0, v, k)));
        }
        var made = new Dictionary<int, int>();
        var bytes = new List<byte>();
        var indexes = new byte[ib];
        var head = (byte[])d.Clone();
        for (int s = 0; s < subs; s++)
        {
            int from = BitConverter.ToInt32(d, subAt + 44 * s), n = BitConverter.ToInt32(d, subAt + 44 * s + 4), least = int.MaxValue, most = 0;
            for (int i = 0; i + 2 < n; i += 3)
            {
                var t = Enumerable.Range(0, 3).Select(k => (int)BitConverter.ToUInt16(d, ibAt + from + 2 * (i + k))).ToArray();
                Func<int, int, double> edge = (e, k) => value(0, t[e], k) - value(0, t[0], k);
                double[] normal = { edge(1, 1) * edge(2, 2) - edge(1, 2) * edge(2, 1), edge(1, 2) * edge(2, 0) - edge(1, 0) * edge(2, 2), edge(1, 0) * edge(2, 1) - edge(1, 1) * edge(2, 0) };
                int axis = Math.Abs(normal[0]) >= Math.Abs(normal[1]) && Math.Abs(normal[0]) >= Math.Abs(normal[2]) ? 0 : Math.Abs(normal[1]) >= Math.Abs(normal[2]) ? 1 : 2, side = same ? 0 : axis + (normal[axis] > 0 ? 3 : 0);
                for (int k = 0; k < 3; k++)
                {
                    int key = t[k] * 6 + side, index;
                    if (!made.TryGetValue(key, out index))
                    {
                        made[key] = index = made.Count;
                        for (int q = 0; q < place; q++) bytes.Add(d[dataAt + t[k] * stride + q]);
                        int a = axis == 0 ? 2 : 0, b = axis == 1 ? 2 : 1;
                        float u = same ? value(3, t[k], 0) : (side % 3 + 0.04f + 0.92f * (value(0, t[k], a) - lo[a]) / (hi[a] - lo[a])) / 3;
                        float w = same ? value(3, t[k], 1) : (side / 3 + 0.04f + 0.92f * (value(0, t[k], b) - lo[b]) / (hi[b] - lo[b])) / 2;
                        bytes.AddRange(BitConverter.GetBytes(u)); bytes.AddRange(BitConverter.GetBytes(w));
                        for (int q = place; q < stride; q++) bytes.Add(d[dataAt + t[k] * stride + q]);
                    }
                    if (index > 65535) return null;
                    BitConverter.GetBytes((ushort)index).CopyTo(indexes, from + 2 * (i + k));
                    least = Math.Min(least, index); most = Math.Max(most, index);
                }
            }
            if (n < 3) continue;
            BitConverter.GetBytes(least).CopyTo(head, subAt + 44 * s + 12);
            BitConverter.GetBytes(most - least + 1).CopyTo(head, subAt + 44 * s + 16);
        }
        indexes.CopyTo(head, ibAt);
        head[vertexHead] |= 16;
        BitConverter.GetBytes(made.Count).CopyTo(head, vertexHead + 4);
        for (int c = 0; c < channels; c++) if (d[chAt + 4 * c + 3] != 0 && d[chAt + 4 * c + 1] >= place) head[chAt + 4 * c + 1] += 8;
        head[chAt + 16] = 0; head[chAt + 17] = (byte)place; head[chAt + 18] = 0; head[chAt + 19] = 2;
        BitConverter.GetBytes(BitConverter.ToInt32(d, stAt) | 16).CopyTo(head, stAt);
        head[stAt + 8] = (byte)(stride + 8);
        return new Writer().Raw(head.Take(dataAt - 4).ToArray()).Int(bytes.Count).Raw(bytes.ToArray()).Align().Raw(d.Skip(tail).ToArray()).Bytes();
    }

    sealed class LightRenderer { public SerializedFile.Obj Obj; public LightMesh Mesh; public float[] World, Normal; public int Map; public float[] Place; public bool Active, Leaf; }

    static void Lightmaps(string folder)
    {
        const short TransformClass = 4, MaterialType = 21, MeshRendererClass = 23, MeshFilterClass = 33, LightClass = 108, LightmapSettingsClass = 157;
        var files = new Dictionary<string, Dictionary<long, SerializedFile.Obj>>();
        var externals = new Dictionary<string, List<string>>();
        Func<string, long, SerializedFile.Obj> find = (name, id) =>
        {
            Dictionary<long, SerializedFile.Obj> objects;
            if (!files.TryGetValue(name, out objects))
            {
                objects = new Dictionary<long, SerializedFile.Obj>();
                try
                {
                    // Unity's own meshes (the road is its plane): Resources/unity default resources
                    var f = SerializedFile.Read(Path.Combine(folder, name.Replace("library/", "Resources/")));
                    foreach (var o in f.Objects) objects[o.PathId] = o;
                    externals[name] = f.Externals.Select(e => e.Path).ToList();
                }
                catch (Exception) { externals[name] = new List<string>(); }
                files[name] = objects;
            }
            SerializedFile.Obj found;
            return objects.TryGetValue(id, out found) ? found : null;
        };
        foreach (var scene in LightScenes)
        {
            string levelPath = Path.Combine(folder, scene.Level);
            SerializedFile level;
            try { level = SerializedFile.Read(levelPath); } catch (Exception) { continue; }
            var settings = level.Objects.Single(o => o.ClassId == LightmapSettingsClass);
            int maps = BitConverter.ToInt32(settings.Data, 8);
            var slots = Enumerable.Range(0, maps).Select(i => new { File = BitConverter.ToInt32(settings.Data, 12 + 16 * i), Id = (long)BitConverter.ToInt32(settings.Data, 16 + 16 * i), Far = (long)BitConverter.ToInt32(settings.Data, 24 + 16 * i) }).ToList();
            if (slots.Any(s => s.File == 0 || find(level.Externals[s.File - 1].Path, s.Id) != null))
                continue; // baked already
            var byId = level.Objects.ToDictionary(o => o.PathId);
            Func<int, long, string, SerializedFile.Obj> get = (file, id, from) =>
            {
                if (file == 0) return from == scene.Level ? (byId.ContainsKey(id) ? byId[id] : null) : find(from, id);
                var ext = from == scene.Level ? level.Externals.Select(e => e.Path).ToList() : externals[from];
                return file <= ext.Count ? find(ext[file - 1], id) : null;
            };
            // the transforms: world matrices (3 x 4)
            var transformOf = new Dictionary<int, SerializedFile.Obj>();
            foreach (var o in level.Objects.Where(o => o.ClassId == TransformClass)) transformOf[BitConverter.ToInt32(o.Data, 4)] = o;
            var worlds = new Dictionary<long, double[]>();
            var actives = new Dictionary<long, bool>();
            Func<SerializedFile.Obj, bool> on = go => { var d = go.Data; int n = BitConverter.ToInt32(d, 0); int p = 4 + 12 * n + 4; p += 4 + (BitConverter.ToInt32(d, p) + 3) / 4 * 4; return d[p + 2] != 0; };
            Func<SerializedFile.Obj, double[]> world = null;
            world = t =>
            {
                double[] w;
                if (worlds.TryGetValue(t.PathId, out w)) return w;
                var f = Enumerable.Range(0, 10).Select(i => (double)BitConverter.ToSingle(t.Data, 8 + 4 * i)).ToArray();
                double x = f[0], y = f[1], z = f[2], q = f[3];
                w = new[]
                {
                    (1 - 2 * (y * y + z * z)) * f[7], 2 * (x * y - z * q) * f[8], 2 * (x * z + y * q) * f[9], f[4],
                    2 * (x * y + z * q) * f[7], (1 - 2 * (x * x + z * z)) * f[8], 2 * (y * z - x * q) * f[9], f[5],
                    2 * (x * z - y * q) * f[7], 2 * (y * z + x * q) * f[8], (1 - 2 * (x * x + y * y)) * f[9], f[6],
                };
                int children = BitConverter.ToInt32(t.Data, 48);
                long father = BitConverter.ToInt32(t.Data, 56 + 8 * children);
                bool active = on(byId[BitConverter.ToInt32(t.Data, 4)]);
                if (father != 0 && byId.ContainsKey(father))
                {
                    var p = world(byId[father]);
                    var r = new double[12];
                    for (int i = 0; i < 3; i++)
                        for (int j = 0; j < 4; j++)
                            r[4 * i + j] = p[4 * i] * w[j] + p[4 * i + 1] * w[4 + j] + p[4 * i + 2] * w[8 + j] + (j == 3 ? p[4 * i + 3] : 0);
                    w = r; active &= actives[father];
                }
                actives[t.PathId] = active;
                return worlds[t.PathId] = w;
            };
            // the sun: the scene's one directional light (type 1), shining along its z
            var sun = level.Objects.Where(o => o.ClassId == LightClass && BitConverter.ToInt32(o.Data, 12) == 1).Select(o => world(transformOf[BitConverter.ToInt32(o.Data, 4)])).First();
            sun[6] *= scene.Lift;
            double sl = Math.Sqrt(sun[2] * sun[2] + sun[6] * sun[6] + sun[10] * sun[10]), sx = -sun[2] / sl, sy = -sun[6] / sl, sz = -sun[10] / sl;
            var filter = level.Objects.Where(o => o.ClassId == MeshFilterClass).GroupBy(o => BitConverter.ToInt32(o.Data, 4)).ToDictionary(g => g.Key, g => g.First());
            var meshes = new Dictionary<string, LightMesh>();
            var list = new List<LightRenderer>();
            int unread = 0, copies = 0;
            foreach (var o in level.Objects.Where(o => o.ClassId == MeshRendererClass && o.Data[11] < maps))
            {
                int go = BitConverter.ToInt32(o.Data, 4);
                SerializedFile.Obj mf;
                LightMesh mesh = null;
                if (filter.TryGetValue(go, out mf))
                {
                    int mfile = BitConverter.ToInt32(mf.Data, 8), mid = BitConverter.ToInt32(mf.Data, 12);
                    string key = mfile + ":" + mid;
                    if (!meshes.TryGetValue(key, out mesh))
                    {
                        var mo = get(mfile, mid, scene.Level);
                        if (mo != null) try { 
                        {
                            mesh = ReadLightMesh(mo.Data);
                            if (mesh != null && mesh.Uv2 == null && mesh.Pos.Length >= 3 * 100)
                            {
                                bool same = mfile > 0 && level.Externals[mfile - 1].Path.StartsWith("library/");
                                byte[] copy = SecondUv(mo.Data, same);
                                if (copy != null) { mesh = ReadLightMesh(copy); mesh.Data = copy; mesh.Id = int.MaxValue - 3100 - ++copies; mesh.Layers = !same; }
                            }
                        } } catch (Exception) { }
                        meshes[key] = mesh;
                    }
                }
                if (mesh == null) unread++;
                else if (mesh.Data != null)
                {
                    BitConverter.GetBytes(slots[0].File).CopyTo(mf.Data, 8);
                    BitConverter.GetBytes((int)mesh.Id).CopyTo(mf.Data, 12);
                }
                var r = new LightRenderer { Obj = o, Mesh = mesh, Map = o.Data[11], Place = Enumerable.Range(0, 4).Select(i => BitConverter.ToSingle(o.Data, 12 + 4 * i)).ToArray() };
                list.Add(r);
                if (mesh == null) continue;
                // material: its shader's name (foliage, lost ones drawn invisible)
                bool drawn = o.Data[8] != 0;
                if (BitConverter.ToInt32(o.Data, 28) > 0)
                {
                    int file = BitConverter.ToInt32(o.Data, 32);
                    var mat = get(file, BitConverter.ToInt32(o.Data, 36), scene.Level);
                    if (mat != null && mat.ClassId == MaterialType)
                    {
                        int p = 4 + (BitConverter.ToInt32(mat.Data, 0) + 3) / 4 * 4;
                        var sh = get(BitConverter.ToInt32(mat.Data, p), BitConverter.ToInt32(mat.Data, p + 4), file == 0 ? scene.Level : level.Externals[file - 1].Path);
                        if (sh != null)
                        {
                            string name = System.Text.Encoding.UTF8.GetString(sh.Data, 4, BitConverter.ToInt32(sh.Data, 0));
                            r.Leaf = name.Contains("Tree");
                            if (name.Contains("Lost material")) drawn = false;
                        }
                    }
                }
                var w = world(transformOf[go]);
                r.Active = drawn && actives[transformOf[go].PathId];
                int n = mesh.Pos.Length / 3;
                r.World = new float[3 * n]; r.Normal = new float[3 * n];
                // normals by the cofactor matrix (mirrored and uneven scales)
                double[] c = { w[5] * w[10] - w[6] * w[9], w[6] * w[8] - w[4] * w[10], w[4] * w[9] - w[5] * w[8], w[2] * w[9] - w[1] * w[10], w[0] * w[10] - w[2] * w[8], w[1] * w[8] - w[0] * w[9], w[1] * w[6] - w[2] * w[5], w[2] * w[4] - w[0] * w[6], w[0] * w[5] - w[1] * w[4] };
                double sign = w[0] * c[0] + w[1] * c[1] + w[2] * c[2] < 0 ? -1 : 1;
                for (int v = 0; v < n; v++)
                {
                    double x = mesh.Pos[3 * v], y = mesh.Pos[3 * v + 1], z = mesh.Pos[3 * v + 2];
                    for (int i = 0; i < 3; i++) r.World[3 * v + i] = (float)(w[4 * i] * x + w[4 * i + 1] * y + w[4 * i + 2] * z + w[4 * i + 3]);
                    x = mesh.Normal[3 * v]; y = mesh.Normal[3 * v + 1]; z = mesh.Normal[3 * v + 2];
                    double nx = sign * (c[0] * x + c[1] * y + c[2] * z), ny = sign * (c[3] * x + c[4] * y + c[5] * z), nz = sign * (c[6] * x + c[7] * y + c[8] * z), l = Math.Sqrt(nx * nx + ny * ny + nz * nz);
                    if (l < 1e-12) { ny = l = 1; }
                    r.Normal[3 * v] = (float)(nx / l); r.Normal[3 * v + 1] = (float)(ny / l); r.Normal[3 * v + 2] = (float)(nz / l);
                }
            }
            var tree = new LightTree();
            foreach (var r in list.Where(r => r.Active))
                for (int i = 0; i < r.Mesh.Tris.Length; i += 3)
                {
                    for (int k = 0; k < 3; k++) for (int a = 0; a < 3; a++) tree.Tri.Add(r.World[3 * r.Mesh.Tris[i + k] + a]);
                    tree.Leaf.Add(r.Leaf);
                }
            tree.Build();
            // the sky's rays: even over the cosine-weighted hemisphere
            const int Rays = 48;
            var disk = Enumerable.Range(0, Rays).Select(i => { double a = i * 2.399963, q = Math.Sqrt((i + 0.5) / Rays); return new[] { q * Math.Cos(a), q * Math.Sin(a), Math.Sqrt(1 - q * q) }; }).ToArray();
            Func<double[], double[], int, int[], float> light = (p, n, salt, stack) =>
            {
                double l = Math.Sqrt(n[0] * n[0] + n[1] * n[1] + n[2] * n[2]); n = new[] { n[0] / l, n[1] / l, n[2] / l };
                double ox = p[0] + 0.03 * n[0], oy = p[1] + 0.03 * n[1], oz = p[2] + 0.03 * n[2];
                double facing = n[0] * sx + n[1] * sy + n[2] * sz, total = 0;
                if (facing > 0 && !tree.Hit(ox, oy, oz, sx, sy, sz, 1e4, salt, stack)) total += scene.Sun * facing;
                // a basis round the normal, turned by the texel
                double[] t = Math.Abs(n[1]) < 0.9 ? new[] { n[2], 0, -n[0] } : new[] { 0, -n[2], n[1] };
                l = Math.Sqrt(t[0] * t[0] + t[1] * t[1] + t[2] * t[2]); t = new[] { t[0] / l, t[1] / l, t[2] / l };
                double[] b = { n[1] * t[2] - n[2] * t[1], n[2] * t[0] - n[0] * t[2], n[0] * t[1] - n[1] * t[0] };
                double turn = (salt * 0.754877) % 1 * 2 * Math.PI, ct = Math.Cos(turn), st = Math.Sin(turn), sky = 0;
                foreach (var r in disk)
                {
                    double u = r[0] * ct - r[1] * st, v = r[0] * st + r[1] * ct;
                    double dx = u * t[0] + v * b[0] + r[2] * n[0], dy = u * t[1] + v * b[1] + r[2] * n[1], dz = u * t[2] + v * b[2] + r[2] * n[2];
                    // the ground's light from below the horizon, as from what a ray hits
                    sky += dy < 0 || tree.Hit(ox, oy, oz, dx, dy, dz, 60, salt, stack) ? scene.Bounce : 1;
                }
                return (float)(total + scene.Sky * sky / Rays);
            };
            var map = Enumerable.Range(0, maps).Select(i => new float[LightSize * LightSize]).ToArray();
            var flat = new float[FlatSize / 2 * (FlatSize / 2)];
            var alone = new List<LightRenderer>();
            var texels = new List<KeyValuePair<int[], double[]>>(); // map, texel; position, normal
            foreach (var r in list)
            {
                if (r.Mesh == null || r.Mesh.Uv2 == null) { alone.Add(r); continue; }
                var uv = r.Mesh.Uv2;
                for (int i = 0; i < r.Mesh.Tris.Length; i += 3)
                {
                    int a = r.Mesh.Tris[i], b = r.Mesh.Tris[i + 1], c = r.Mesh.Tris[i + 2];
                    Func<int, double> px = v => (uv[2 * v] * r.Place[0] + r.Place[2]) * LightSize - 0.5, py = v => (uv[2 * v + 1] * r.Place[1] + r.Place[3]) * LightSize - 0.5;
                    double ax = px(a), ay = py(a), bx = px(b), by = py(b), cx = px(c), cy = py(c), area = (bx - ax) * (cy - ay) - (cx - ax) * (by - ay);
                    if (Math.Max(Math.Max(ax, bx), cx) - Math.Min(Math.Min(ax, bx), cx) > LightSize) continue;
                    for (int y = (int)Math.Floor(Math.Min(Math.Min(ay, by), cy)); y <= Math.Ceiling(Math.Max(Math.Max(ay, by), cy)); y++)
                        for (int x = (int)Math.Floor(Math.Min(Math.Min(ax, bx), cx)); x <= Math.Ceiling(Math.Max(Math.Max(ax, bx), cx)); x++)
                        {
                            if (x < 0 || y < 0 || x >= LightSize || y >= LightSize) continue;
                            // the triangle's nearest point to the texel, within a texel's reach
                            double v = 1 / 3.0, w = 1 / 3.0;
                            if (Math.Abs(area) > 1e-9) { v = ((x - ax) * (cy - ay) - (cx - ax) * (y - ay)) / area; w = ((bx - ax) * (y - ay) - (x - ax) * (by - ay)) / area; }
                            v = Math.Max(0, Math.Min(1, v)); w = Math.Max(0, Math.Min(1, w));
                            if (v + w > 1) { double s = v + w; v /= s; w /= s; }
                            double u = 1 - v - w, gx = u * ax + v * bx + w * cx - x, gy = u * ay + v * by + w * cy - y, gap = gx * gx + gy * gy;
                            if (gap > 0.75) continue;
                            var q = new double[8];
                            for (int k = 0; k < 3; k++) { q[k] = u * r.World[3 * a + k] + v * r.World[3 * b + k] + w * r.World[3 * c + k]; q[3 + k] = u * r.Normal[3 * a + k] + v * r.Normal[3 * b + k] + w * r.Normal[3 * c + k]; }
                            q[6] = gap;
                            if (r.Mesh.Layers)
                            {
                                // a side's view: the outermost surface's light
                                var P = r.Mesh.Pos; double[] e = { P[3 * b] - P[3 * a], P[3 * b + 1] - P[3 * a + 1], P[3 * b + 2] - P[3 * a + 2] }, g = { P[3 * c] - P[3 * a], P[3 * c + 1] - P[3 * a + 1], P[3 * c + 2] - P[3 * a + 2] };
                                double[] z = { e[1] * g[2] - e[2] * g[1], e[2] * g[0] - e[0] * g[2], e[0] * g[1] - e[1] * g[0] };
                                int axis = Math.Abs(z[0]) >= Math.Abs(z[1]) && Math.Abs(z[0]) >= Math.Abs(z[2]) ? 0 : Math.Abs(z[1]) >= Math.Abs(z[2]) ? 1 : 2;
                                q[7] = -Math.Sign(z[axis]) * (u * P[3 * a + axis] + v * P[3 * b + axis] + w * P[3 * c + axis]);
                            }
                            texels.Add(new KeyValuePair<int[], double[]>(new[] { r.Map, y * LightSize + x }, q));
                        }
                }
            }
            // a texel once, by the triangle nearest to its middle
            var best = texels.GroupBy(t => (long)t.Key[0] * LightSize * LightSize + t.Key[1]).Select(g => g.OrderBy(t => t.Value[6] > 0.01).ThenBy(t => t.Value[7]).ThenBy(t => t.Value[6]).First()).ToArray();
            for (int m = 0; m < maps; m++) for (int i = 0; i < map[m].Length; i++) map[m][i] = -1;
            Parallel.For(0, best.Length, () => new int[256], (i, s, stack) =>
            {
                var q = best[i].Value;
                map[best[i].Key[0]][best[i].Key[1]] = light(new[] { q[0], q[1], q[2] }, new[] { q[3], q[4] + 1e-6, q[5] }, best[i].Key[1], stack);
                return stack;
            }, s => { });
            // round the islands: the filter's reach
            foreach (var m in map)
                for (int pass = 0; pass < 3; pass++)
                {
                    var from = (float[])m.Clone();
                    for (int y = 0; y < LightSize; y++)
                        for (int x = 0; x < LightSize; x++)
                        {
                            if (from[y * LightSize + x] >= 0) continue;
                            float sum = 0; int n = 0;
                            for (int dy = -1; dy <= 1; dy++) for (int dx = -1; dx <= 1; dx++)
                            {
                                int u = x + dx, v = y + dy;
                                if (u >= 0 && v >= 0 && u < LightSize && v < LightSize && from[v * LightSize + u] >= 0) { sum += from[v * LightSize + u]; n++; }
                            }
                            if (n > 0) m[y * LightSize + x] = sum / n;
                        }
                }
            if (alone.Count > flat.Length) throw new InvalidDataException(scene.Level + ": " + alone.Count + " renderers without a second UV set");
            float mean = best.Length == 0 ? 0.4f : best.Average(t => map[t.Key[0]][t.Key[1]]);
            Parallel.For(0, alone.Count, () => new int[256], (i, s, stack) =>
            {
                var r = alone[i];
                double sum = 0; int n = 0;
                if (r.Mesh != null)
                    for (int k = 0, step = Math.Max(1, r.Mesh.Tris.Length / 3 / 60); k < r.Mesh.Tris.Length / 3; k += step, n++)
                    {
                        int[] t = { r.Mesh.Tris[3 * k], r.Mesh.Tris[3 * k + 1], r.Mesh.Tris[3 * k + 2] };
                        Func<float[], int, double> mid = (f, a) => (f[3 * t[0] + a] + f[3 * t[1] + a] + f[3 * t[2] + a]) / 3.0;
                        sum += light(new[] { mid(r.World, 0), mid(r.World, 1), mid(r.World, 2) }, new[] { mid(r.Normal, 0), mid(r.Normal, 1) + 1e-6, mid(r.Normal, 2) }, k, stack);
                    }
                flat[i] = n > 0 ? (float)(sum / n) : mean;
                return stack;
            }, s => { });
            // the textures, in the lost ones' place; the direction maps even (every normal alike)
            Func<string, int, Func<int, float>, byte[]> texture = (name, size, at) =>
            {
                var px = new byte[4 * size * size];
                for (int i = 0; i < size * size; i++)
                {
                    byte v = (byte)Math.Max(0, Math.Min(255, Math.Round(at(i) * 255 / (8 * LightAlpha / 255.0))));
                    px[4 * i] = px[4 * i + 1] = px[4 * i + 2] = v; px[4 * i + 3] = LightAlpha;
                }
                return new Writer().Str(name).Int(size).Int(size).Int(px.Length).Int(4).Bool(false).Bool(false).Bool(true).Align()
                    .Int(1).Int(2).Int(1).Int(1).Int(0).Int(1).Int(2).Int(0).Int(px.Length).Raw(px).Align().Bytes();
            };
            string home = level.Externals[slots[0].File - 1].Path, homePath = Path.Combine(folder, home);
            var store = SerializedFile.Read(homePath);
            long added = int.MaxValue - 3000, even = added - 1;
            Action<long, byte[]> put = (id, data) => { store.Objects.RemoveAll(o => o.PathId == id); store.Objects.Add(new SerializedFile.Obj { PathId = id, TypeId = TextureClass, ClassId = TextureClass, Data = data }); };
            for (int m = 0; m < maps; m++)
            {
                put(slots[m].Id, texture("LightmapFar-" + m, LightSize, i => Math.Max(0, map[m][i])));
                put(slots[m].Far, texture("LightmapScale-" + m, 4, i => 0.577f));
            }
            put(added, texture("LightmapFar-" + maps, FlatSize, i => flat[i / FlatSize / 2 * (FlatSize / 2) + i % FlatSize / 2]));
            put(even, texture("LightmapScale-" + maps, 4, i => 0.577f));
            foreach (var m in meshes.Values.Where(m => m != null && m.Data != null))
            {
                store.Objects.RemoveAll(o => o.PathId == m.Id);
                store.Objects.Add(new SerializedFile.Obj { PathId = m.Id, TypeId = MeshClass, ClassId = MeshClass, Data = m.Data });
            }
            store.Objects.Sort((a, b) => a.PathId.CompareTo(b.PathId));
            store.DataAlign = BigEndian(File.ReadAllBytes(homePath), 12);
            Replace(homePath, p => File.WriteAllBytes(p, store.Write()));
            files.Remove(home);
            // the scene: the added map, the renderers without a second UV set on their texel of it
            var data2 = settings.Data.ToList();
            data2.InsertRange(12 + 16 * maps, new Writer().Int(slots[0].File).Int((int)added).Int(slots[0].File).Int((int)even).Bytes());
            data2[8] = (byte)(maps + 1);
            settings.Data = data2.ToArray();
            for (int i = 0; i < alone.Count; i++)
            {
                var d = alone[i].Obj.Data;
                d[11] = (byte)maps;
                var place = new[] { 0f, 0f, (2 * (i % (FlatSize / 2)) + 1f) / FlatSize, (2 * (i / (FlatSize / 2)) + 1f) / FlatSize };
                for (int k = 0; k < 4; k++) BitConverter.GetBytes(place[k]).CopyTo(d, 12 + 4 * k);
            }
            level.DataAlign = BigEndian(File.ReadAllBytes(levelPath), 12);
            Replace(levelPath, p => File.WriteAllBytes(p, level.Write()));
            Console.WriteLine("{0}: {1} lightmaps baked, {2} texels, mean light {3:0.00}; {4} meshes given a second UV set; {5} renderers on one texel ({6} without a mesh); {7} triangles", scene.Level, maps, best.Length, mean, copies, alone.Count, unread, tree.Tri.Count / 9);
        }
    }
}
