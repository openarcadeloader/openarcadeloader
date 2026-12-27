// Monster Eye 5D: Stage 5's red rescue helicopter, its lost meshes (sharedassets103 27, 32, 36,
// 40: no partial decode, no readable helicopter anywhere) generated (docs/IMPLEMENTATION.md,
// Monster Eye 5D, "Stage 5's helicopter").
//
// `heli:<scene>:<renderer object>:<part>` mesh rows (lost-objects.tsv): a rough helicopter of
// the cabinet video's kind (a Black Hawk: long cabin, engine hump, tail boom and fin, four
// blade rotors) built in the frame of the model's body bone Bone001 (+x the tail, +y up, the
// main rotor's hub 1.5 above its origin, the tail rotor's 9.07 behind it: Bone002 and
// Bone003's rest positions, skids 1.5 below), placed by the bones' rest pose in <scene>, each
// part on the renderer's one bone (the scene's SkinnedMeshRenderer of the lost mesh):
// - `body` (helic01 1, Bone001): fuselage (its sliding doors open on both sides, a white band
//   below them), the cabin's inside (walls, bulkheads, a bench), engine hump, tail boom, fin,
//   stabiliser, skids;
// - `glass` (helic02, Bone001, its own material): windscreen and cabin windows;
// - `rotor` (helic01 2, Bone002): mast, hub and four blades round Bone002's local x (the
//   cutscene clips spin it round that axis);
// - `tailrotor` (helic01, Bone003): hub and four blades round Bone003's local x (sideways).
// UVs: the cabin's inside (the video's red walls and seats) u < 0.1, then the gun's tan, the
// dashboard's screens, the seats' red, the cockpit's black and the gauges (HeliTan..HeliGauge), the white band 0.4-0.5, the body's paint u < 0.5, the rotors' grey 0.5-0.75, the skids' and mast's dark 0.75-1
// (the `uv:` texture of the body material, sharedassets103:6, gives the colours).
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;

public static partial class MonsterEyeRebuild
{
    /// A helicopter part being built, in the body bone's frame.
    sealed class HeliParts
    {
        public List<double[]> V = new List<double[]>(), N = new List<double[]>();
        public List<float[]> UV = new List<float[]>();
        public List<int> T = new List<int>();

        /// a triangle, wound so that its face looks along `outward` (Unity's front faces)
        public void Tri(int a, int b, int c, double[] outward)
        {
            var n = Cross(Sub(V[b], V[a]), Sub(V[c], V[a]));
            if (Dot(n, outward) < 0) { int t = b; b = c; c = t; }
            T.Add(a); T.Add(b); T.Add(c);
        }

        int Vertex(double[] p, double[] n, float u)
        {
            V.Add(p); N.Add(Scale(n, 1 / Math.Max(1e-9, Len(n)))); UV.Add(new[] { u, 0.5f });
            return V.Count - 1;
        }

        /// a closed hull of cross sections along x (each `x, half width, bottom, top`, a
        /// superellipse of exponent `e`), capped at both ends; only the faces whose angle (0 the
        /// side +z, pi/2 the top) and station pass `keep` when given, pushed out by `offset`;
        /// `inside` faces it inward (the cabin's walls seen through its open doors)
        public void Loft(double[][] st, double e, float u, int sides = 28, Func<double, double, bool> keep = null, double offset = 0, bool inside = false)
        {
            int first = V.Count;
            Func<double, double> pw = s => Math.Sign(s) * Math.Pow(Math.Abs(s), 2 / e);
            for (int i = 0; i < st.Length; i++)
                for (int j = 0; j <= sides; j++)
                {
                    double a = 2 * Math.PI * j / sides, cy = (st[i][2] + st[i][3]) / 2, ry = (st[i][3] - st[i][2]) / 2;
                    double c = Math.Cos(a), s = Math.Sin(a);
                    // the superellipse's normal: the gradient of |z/hw|^e + |y/ry|^e
                    var n = new[] { 0.0, Math.Sign(s) * Math.Pow(Math.Abs(s), 2 - 2 / e) / ry, Math.Sign(c) * Math.Pow(Math.Abs(c), 2 - 2 / e) / st[i][1] };
                    n = Scale(n, 1 / Math.Max(1e-9, Len(n)));
                    var p = new[] { st[i][0], cy + ry * pw(s), st[i][1] * pw(c) };
                    Vertex(Add(p, Scale(n, offset)), inside ? Scale(n, -1) : n, u);
                }
            for (int i = 0; i + 1 < st.Length; i++)
                for (int j = 0; j < sides; j++)
                {
                    if (keep != null && !keep(2 * Math.PI * (j + 0.5) / sides, (st[i][0] + st[i + 1][0]) / 2)) continue;
                    int a0 = first + i * (sides + 1) + j, a1 = a0 + 1, b0 = a0 + sides + 1, b1 = b0 + 1;
                    var o = Add(Add(N[a0], N[a1]), Add(N[b0], N[b1]));
                    Tri(a0, b0, a1, o); Tri(a1, b0, b1, o);
                }
            if (keep != null) return;
            // end caps: a fan round each end's centre
            foreach (int i in new[] { 0, st.Length - 1 })
            {
                var dir = new double[] { i == 0 ? -1 : 1, 0, 0 };
                int centre = Vertex(new[] { st[i][0], (st[i][2] + st[i][3]) / 2, 0 }, dir, u);
                int ring = V.Count;
                for (int j = 0; j <= sides; j++) Vertex(V[first + i * (sides + 1) + j], dir, u);
                for (int j = 0; j < sides; j++) Tri(centre, ring + j, ring + j + 1, dir);
            }
        }

        /// a flat cross section of the loft's superellipse (`x, half width, bottom, top`) shrunk
        /// by `inset`, facing along x's `dir` (the cabin's bulkheads)
        public void Section(double[] st, double e, double inset, double dir, float u, int sides = 28)
        {
            Func<double, double> pw = s => Math.Sign(s) * Math.Pow(Math.Abs(s), 2 / e);
            var n = new double[] { dir, 0, 0 };
            double cy = (st[2] + st[3]) / 2, ry = (st[3] - st[2]) / 2 - inset, hw = st[1] - inset;
            int centre = Vertex(new[] { st[0], cy, 0 }, n, u), ring = V.Count;
            for (int j = 0; j <= sides; j++)
            {
                double a = 2 * Math.PI * j / sides;
                Vertex(new[] { st[0], cy + ry * pw(Math.Sin(a)), hw * pw(Math.Cos(a)) }, n, u);
            }
            for (int j = 0; j < sides; j++) Tri(centre, ring + j, ring + j + 1, n);
        }

        /// a hexahedron from its 8 corners (bottom face 0-3, top 4-7, same order), flat faces
        public void Hex(double[][] c, float u)
        {
            var centre = new double[3];
            foreach (var p in c) centre = Add(centre, Scale(p, 1.0 / 8));
            int[][] faces = { new[] { 0, 1, 2, 3 }, new[] { 4, 5, 6, 7 }, new[] { 0, 1, 5, 4 }, new[] { 1, 2, 6, 5 }, new[] { 2, 3, 7, 6 }, new[] { 3, 0, 4, 7 } };
            foreach (var f in faces)
            {
                var fc = Scale(Add(Add(c[f[0]], c[f[1]]), Add(c[f[2]], c[f[3]])), 0.25);
                var n = Cross(Sub(c[f[1]], c[f[0]]), Sub(c[f[3]], c[f[0]]));
                if (Dot(n, Sub(fc, centre)) < 0) n = Scale(n, -1);
                int k = V.Count;
                foreach (int i in f) Vertex(c[i], n, u);
                Tri(k, k + 1, k + 2, n); Tri(k, k + 2, k + 3, n);
            }
        }

        /// a box round `centre` along unit axes `a`, `b` and their cross, half sizes `h`
        public void Box(double[] centre, double[] a, double[] b, double[] h, float u)
        {
            var c = Cross(a, b);
            var corners = new double[8][];
            for (int k = 0; k < 8; k++)
            {
                double sa = (k & 1) == 0 ? -1 : 1, sb = ((k >> 1) & 1) == 0 ? -1 : 1, sc = k < 4 ? -1 : 1;
                if ((k & 3) == 2 || (k & 3) == 3) sa = -sa;     // 0-3 round the face
                corners[k] = Add(centre, Add(Scale(a, sa * h[0]), Add(Scale(b, sb * h[1]), Scale(c, sc * h[2]))));
            }
            Hex(corners, u);
        }

        /// a capped cylinder from p0 to p1
        public void Cylinder(double[] p0, double[] p1, double r, float u, int sides = 12)
        {
            var ax = Sub(p1, p0); ax = Scale(ax, 1 / Len(ax));
            var p = Math.Abs(ax[1]) < 0.9 ? Cross(ax, new double[] { 0, 1, 0 }) : Cross(ax, new double[] { 1, 0, 0 });
            p = Scale(p, 1 / Len(p)); var q = Cross(ax, p);
            int first = V.Count;
            foreach (var end in new[] { p0, p1 })
                for (int j = 0; j <= sides; j++)
                {
                    double a = 2 * Math.PI * j / sides;
                    var n = Add(Scale(p, Math.Cos(a)), Scale(q, Math.Sin(a)));
                    Vertex(Add(end, Scale(n, r)), n, u);
                }
            for (int j = 0; j < sides; j++)
            {
                int a0 = first + j, a1 = a0 + 1, b0 = a0 + sides + 1, b1 = b0 + 1;
                var o = Add(N[a0], N[a1]);
                Tri(a0, b0, a1, o); Tri(a1, b0, b1, o);
            }
            foreach (var end in new[] { p0, p1 })
            {
                var dir = end == p0 ? Scale(ax, -1) : ax;
                int centre = Vertex(end, dir, u), ring = V.Count;
                for (int j = 0; j <= sides; j++)
                {
                    double a = 2 * Math.PI * j / sides;
                    Vertex(Add(end, Scale(Add(Scale(p, Math.Cos(a)), Scale(q, Math.Sin(a))), r)), dir, u);
                }
                for (int j = 0; j < sides; j++) Tri(centre, ring + j, ring + j + 1, dir);
            }
        }

        /// `blades` rotor blades round `axis` at `hub`, from `root` to `radius`, chord and thickness
        public void Rotor(double[] hub, double[] axis, double[] first, int blades, double root, double radius, double chord, double thick, float u)
        {
            for (int k = 0; k < blades; k++)
            {
                double a = 2 * Math.PI * k / blades;
                // the blade's span direction: `first` turned round the axis
                var span = Add(Scale(first, Math.Cos(a)), Scale(Cross(axis, first), Math.Sin(a)));
                var centre = Add(hub, Scale(span, (root + radius) / 2));
                Box(centre, span, Cross(axis, span), new[] { (radius - root) / 2, chord / 2, thick / 2 }, u);
            }
        }
    }

    // the body bone's frame: the cabin's stations (x, half width, bottom, top), the tail boom's
    static readonly double[][] HeliCabin =
    {
        new[] { -5.05, 0.10, -0.25, -0.05 }, new[] { -4.85, 0.55, -0.62, 0.18 }, new[] { -4.4, 0.92, -0.85, 0.52 },
        new[] { -3.6, 1.12, -0.95, 0.80 }, new[] { -2.7, 1.18, -0.97, 0.90 }, new[] { 1.4, 1.18, -0.97, 0.90 },
        new[] { 2.3, 1.05, -0.85, 0.88 }, new[] { 3.0, 0.75, -0.45, 0.84 }, new[] { 3.5, 0.48, -0.05, 0.80 },
    };
    static readonly double[][] HeliBoom =
    {
        new[] { 3.2, 0.50, -0.10, 0.82 }, new[] { 5.5, 0.36, 0.25, 0.95 }, new[] { 8.0, 0.27, 0.65, 1.15 }, new[] { 9.4, 0.20, 0.85, 1.30 },
    };

    const float HeliRed = 0.225f, HeliTan = 0.125f, HeliScreen = 0.175f, HeliBlack = 0.325f, HeliGauge = 0.375f, HeliWhite = 0.45f, HeliDark = 0.875f;

    /// What Cut09's camera sees of the cabin at the +z door (cabinet video 61:21-61:24, 62:08-62:11):
    /// the door's front edge, a curved red and white pillar on the left, a mounted gun and two red
    /// seat backs. Placed by the picture: slopes right and up of the camera (0.45 m ahead of the body
    /// bone, 0.1 m over it, looking out along +z), at a distance.
    static void DoorView(HeliParts h)
    {
        Func<double, double, double, double[]> at = (x, y, d) => new[] { -0.45 + x * d, 0.1 + y * d, d };
        int first = h.T.Count;
        // the pillar's right edge from the top down; strips side by side to its left
        double[][] edge =
        {
            new[] { -0.62, 1.10 }, new[] { -0.56, 0.60 }, new[] { -0.52, 0.36 }, new[] { -0.462, 0.172 }, new[] { -0.36, 0.042 },
            new[] { -0.277, -0.026 }, new[] { -0.232, -0.094 }, new[] { -0.231, -0.17 }, new[] { -0.24, -0.60 },
        };
        // from, to (slope left of the edge), colour above and below the edge's 4th point
        double[][] strips =
        {
            new[] { 0.00, 0.045, HeliRed, HeliWhite }, new[] { 0.045, 0.06, HeliBlack, HeliRed }, new[] { 0.06, 0.10, HeliWhite, HeliBlack },
            new[] { 0.10, 0.15, HeliWhite, HeliRed }, new[] { 0.15, 0.17, HeliBlack, HeliWhite }, new[] { 0.17, 0.75, HeliRed, HeliRed },
        };
        for (int i = 0; i + 1 < edge.Length; i++)
            foreach (var s in strips)
            {
                double[] a = edge[i], b = edge[i + 1];
                h.Hex(new[]
                {
                    at(b[0] - s[1], b[1], 1.12), at(b[0] - s[0], b[1], 1.12), at(b[0] - s[0], b[1], 1.18), at(b[0] - s[1], b[1], 1.18),
                    at(a[0] - s[1], a[1], 1.12), at(a[0] - s[0], a[1], 1.12), at(a[0] - s[0], a[1], 1.18), at(a[0] - s[1], a[1], 1.18),
                }, (float)(i < 4 ? s[2] : s[3]));
            }
        // the seat backs: a low ridge along the top; the second one nearer
        Action<double, double, double, double, double, double, double, double> seat = (x0, y0, xm, ym, x1, y1, d0, d1) =>
        {
            foreach (var q in new[] { new[] { x0, y0, xm, ym }, new[] { xm, ym, x1, y1 } })
                h.Hex(new[]
                {
                    at(q[0], -0.75, d0), at(q[2], -0.75, d0), at(q[2], -0.75, d1), at(q[0], -0.75, d1),
                    at(q[0], q[1], d0), at(q[2], q[3], d0), at(q[2], q[3] + 0.012, d1), at(q[0], q[1] + 0.012, d1),
                }, HeliRed);
        };
        seat(0.148, -0.039, 0.24, -0.021, 0.328, -0.036, 0.98, 1.10);
        seat(0.342, -0.014, 0.47, -0.002, 0.70, -0.012, 0.86, 0.98);
        // the gun: a thick housing, its post, the arm and the dark ledge under them
        h.Cylinder(at(-0.36, 0.022, 1.12), at(-0.10, -0.012, 1.10), 0.062, HeliTan, 20);
        h.Cylinder(at(-0.10, -0.012, 1.10), at(-0.04, -0.020, 1.10), 0.050, HeliTan, 20);
        h.Cylinder(at(-0.19, -0.04, 1.10), at(-0.19, -0.60, 1.10), 0.022, HeliTan);
        h.Cylinder(at(-0.16, -0.115, 1.08), at(0.05, -0.085, 1.08), 0.034, HeliDark);
        h.Cylinder(at(0.05, -0.085, 1.08), at(0.16, -0.080, 1.08), 0.024, HeliDark);
        h.Hex(new[]
        {
            at(-0.42, -0.60, 1.06), at(0.16, -0.60, 1.06), at(0.16, -0.60, 1.14), at(-0.42, -0.60, 1.14),
            at(-0.42, -0.24, 1.06), at(0.16, -0.20, 1.06), at(0.16, -0.20, 1.14), at(-0.42, -0.24, 1.14),
        }, HeliDark);
        // only the faces turned to that camera: seen from outside (Cut15 flies up to this door and the
        // heroes in it) nothing of this stands in the way
        var eye = at(0, 0, 0);
        var kept = new List<int>();
        for (int i = first; i < h.T.Count; i += 3)
            if (Enumerable.Range(i, 3).Any(k => Dot(h.N[h.T[k]], Sub(eye, h.V[h.T[k]])) > 0))
                kept.AddRange(h.T.GetRange(i, 3));
        h.T.RemoveRange(first, h.T.Count - first);
        h.T.AddRange(kept);
    }

    /// What Cut09's camera sees from inside the nose (61:37-61:38, 61:42-61:45, 62:17-62:23): the dark
    /// frame round the windshield and the side windows, the dashboard under it. Directions from the
    /// camera (2.9 m ahead of the body bone, 0.1 m over it, looking ahead): degrees right, slope up.
    /// The hull and its glass face outward: not seen from here, and hiding this from outside.
    static void CockpitView(HeliParts h)
    {
        Func<double, double, double, double[]> at = (az, y, d) =>
        {
            double a = az * Math.PI / 180;
            return new[] { -2.9 - Math.Cos(a) * d, 0.1 + y * d, Math.Sin(a) * d };
        };
        const double r = 0.72;
        // a dark pane between two edges, each (degrees, slope) at its bottom and top
        Action<double, double, double, double, double, double, double, double> pane = (b0, yb0, t0, yt0, b1, yb1, t1, yt1) =>
            h.Hex(new[]
            {
                at(b0, yb0, r), at(b1, yb1, r), at(b1, yb1, r + 0.04), at(b0, yb0, r + 0.04),
                at(t0, yt0, r), at(t1, yt1, r), at(t1, yt1, r + 0.04), at(t0, yt0, r + 0.04),
            }, HeliBlack);
        for (int a = -32; a < 32; a += 8)
        {
            Func<int, double> top = x => 0.180 - 0.00002 * x * x;
            pane(a, top(a), a, 0.80, a + 8, top(a + 8), a + 8, 0.80);
            pane(a, -0.80, a, a == -32 ? -0.27 : -0.165, a + 8, -0.80, a + 8, a == 24 ? -0.27 : -0.165);
        }
        foreach (int s in new[] { -1, 1 })
        {
            pane(s * 36, -0.80, s * 32, 0.16, s * 45, -0.80, s * 41, 0.16);     // the post
            pane(s * 32, 0.15, s * 32, 0.80, s * 58, 0.13, s * 58, 0.80);       // over the side window
            pane(s * 36, -0.80, s * 36, -0.34, s * 68, -0.80, s * 68, -0.34);   // under it
            for (int k = 0; k < 3; k++)                                         // behind it, to the door
            {
                double t0 = 57 + k * 35 / 3.0, t1 = 57 + (k + 1) * 35 / 3.0, b0 = 66 + k * 26 / 3.0, b1 = 66 + (k + 1) * 26 / 3.0;
                pane(s * b0, -0.80, s * t0, 0.80, s * b1, -0.80, s * t1, 0.80);
            }
        }
        // the dashboard: screens and gauges on its face
        Action<double, double, double, double, float> lamp = (az, y, w, hgt, u) =>
        {
            double d = r - 0.012;
            h.Hex(new[]
            {
                at(az - w, y - hgt, d), at(az + w, y - hgt, d), at(az + w, y - hgt, d + 0.02), at(az - w, y - hgt, d + 0.02),
                at(az - w, y + hgt, d), at(az + w, y + hgt, d), at(az + w, y + hgt, d + 0.02), at(az - w, y + hgt, d + 0.02),
            }, u);
        };
        foreach (double x in new[] { -13.0, 13.0 })
        {
            lamp(x - 3.6, -0.205, 1.5, 0.017, HeliScreen);
            lamp(x + 1.2, -0.205, 1.5, 0.017, HeliScreen);
            for (int k = 0; k < 4; k++) lamp(x - 5 + 2.6 * k, -0.180, 0.45, 0.004, HeliGauge);
            for (int k = 0; k < 5; k++) lamp(x - 5 + 2.2 * k, -0.236, 0.6, 0.008, k == 2 ? HeliRed : HeliGauge);
        }
        for (int k = 0; k < 5; k++)
            foreach (double y in new[] { -0.184, -0.210, -0.236 })
                lamp(-3.2 + 1.6 * k, y, 0.4, 0.005, k == 2 ? HeliTan : HeliGauge);
    }

    /// A `heli` mesh row (see the file's comment).
    static byte[] HelicopterMesh(string folder, string spec, long meshId, string name)
    {
        var f = spec.Split(':');
        string scene = f[0], obj = f[1], part = f[2];
        var rig = Rig.Read(folder, scene, obj, meshId);
        long body = rig.Find("Bone001");
        if (body == 0) throw new InvalidDataException(scene + " " + obj + ": no Bone001");
        var bodyWorld = rig.World(body);
        var h = new HeliParts();
        const float paint = 0.25f, grey = 0.625f, dark = 0.875f, inner = 0.05f, white = 0.45f;
        // the cabin's sliding doors, open on both sides (the video's rescue: Bruce leaning out,
        // Cut15's camera at the door, 41:43-41:58): no hull there, the cabin's inside seen
        Func<double, double, bool> door = (a, x) => x > -0.9 && x < 1.3 && Math.Sin(a) > -0.8 && Math.Sin(a) < 0.72;
        var up = new double[] { 0, 1, 0 }; var side = new double[] { 0, 0, 1 }; var back = new double[] { 1, 0, 0 };
        if (part == "body")
        {
            h.Loft(HeliCabin, 2.6, paint, 28, (a, x) => !door(a, x));
            // a white band along the lower hull, under the doors
            h.Loft(HeliCabin, 2.6, white, 28, (a, x) => x > -4.4 && x < 2.6 && Math.Sin(a) > -0.62 && Math.Sin(a) < -0.4 && !door(a, x), 0.01);
            // the cabin's inside: walls, floor and roof facing in, a bulkhead at each end, a bench
            // (not across the doors: Cut09's camera sits inside and looks out through one)
            h.Loft(HeliCabin, 2.6, inner, 28, (a, x) => x > -2.7 && x < 2.3 && !door(a, x), -0.06, true);
            h.Section(HeliCabin[4], 2.6, 0.06, 1, inner);
            h.Section(HeliCabin[6], 2.6, 0.06, -1, inner);
            h.Box(new[] { 2.0, -0.62, 0.0 }, back, side, new[] { 0.22, 0.95, 0.14 }, inner);
            // the door on the -z side: a pillar at its front edge, a seat back inside its rear half
            h.Box(new[] { -0.98, -0.10, -1.09 }, back, side, new[] { 0.08, 0.09, 0.75 }, inner);
            foreach (double y in new[] { -0.15, 0.25 })
                h.Box(new[] { -0.98, y, -1.09 }, back, side, new[] { 0.085, 0.095, 0.06 }, white);
            h.Box(new[] { 0.30, -0.45, -0.72 }, back, side, new[] { 0.30, 0.20, 0.38 }, inner);
            DoorView(h);
            CockpitView(h);
            h.Loft(HeliBoom, 2.2, paint, 16);
            // the engine hump over the cabin, under the mast
            h.Loft(new[] { new[] { -1.6, 0.30, 0.70, 0.95 }, new[] { -1.1, 0.70, 0.70, 1.22 }, new[] { 1.6, 0.72, 0.70, 1.25 }, new[] { 2.8, 0.45, 0.70, 1.05 }, new[] { 3.4, 0.15, 0.75, 0.90 } }, 3, paint, 16);
            // the fin (swept back, the tail rotor on its -z side) and the horizontal stabiliser
            double fz = 0.07;
            h.Hex(new[]
            {
                new[] { 7.9, 1.0, -fz }, new[] { 9.4, 1.0, -fz }, new[] { 9.4, 1.0, fz }, new[] { 7.9, 1.0, fz },
                new[] { 8.8, 3.0, -fz }, new[] { 9.75, 3.0, -fz }, new[] { 9.75, 3.0, fz }, new[] { 8.8, 3.0, fz },
            }, paint);
            h.Box(new[] { 9.1, 1.0, 0.0 }, back, side, new[] { 0.45, 1.9, 0.05 }, paint);
            // skids: two tubes on two struts each
            foreach (double z in new[] { -1.15, 1.15 })
            {
                h.Cylinder(new[] { -3.4, -1.45, z }, new[] { 2.2, -1.45, z }, 0.07, dark);
                h.Cylinder(new[] { -3.4, -1.45, z }, new[] { -3.75, -1.25, z }, 0.07, dark);
                foreach (double x in new[] { -2.2, 1.0 })
                    h.Cylinder(new[] { x, -1.45, z }, new[] { x, -0.85, z * 0.8 }, 0.06, dark);
            }
        }
        else if (part == "glass")
        {
            // the windscreen: the cabin's nose above the chin, and the cockpit's side windows
            h.Loft(HeliCabin, 2.6, 0.5f, 28, (a, x) =>
            {
                double s = Math.Sin(a);
                return x < -3.0 && x > -4.95 && s > (x < -4.4 ? -0.05 : 0.15)
                    || x > -2.6 && x < -1.4 && s > 0.05 && s < 0.65            // the cockpit's doors
                    || x > 1.45 && x < 2.1 && s > 0.1 && s < 0.6 && Math.Abs(Math.Cos(a)) > 0.75;   // the cabin's, behind the doors
            }, 0.04);
        }
        else if (part == "rotor")
        {
            h.Cylinder(new[] { 0.0, 1.15, 0.0 }, new[] { 0.0, 1.62, 0.0 }, 0.15, dark);
            h.Cylinder(new[] { 0.0, 1.52, 0.0 }, new[] { 0.0, 1.72, 0.0 }, 0.38, grey);
            h.Rotor(new[] { 0.0, 1.62, 0.0 }, up, new[] { 0.7071, 0, 0.7071 }, 4, 0.3, 7.4, 0.55, 0.06, grey);
        }
        else if (part == "tailrotor")
        {
            var hub = new[] { 9.074, 1.815, -0.296 };
            var axis = new double[] { 0, 0, -1 };
            h.Cylinder(Add(hub, Scale(axis, -0.25)), Add(hub, Scale(axis, 0.12)), 0.12, dark);
            h.Rotor(hub, axis, up, 4, 0.1, 1.55, 0.26, 0.04, grey);
        }
        else throw new InvalidDataException(spec + ": part " + part);
        var verts = h.V.Select(v => Point(bodyWorld, v)).ToList();
        var normals = h.N.Select(n => Dir(bodyWorld, n)).ToList();
        var skinIndex = verts.Select(v => new[] { 0, 0, 0, 0 }).ToList();
        var skinWeight = verts.Select(v => new[] { 1f, 0, 0, 0 }).ToList();
        if (rig.Bones.Count != 1) throw new InvalidDataException(scene + " " + obj + ": " + rig.Bones.Count + " bones, one expected");
        return SkinnedMeshBytes(folder, name, rig.Bones, rig.Bones.Select(rig.World).ToList(), rig.World(rig.Renderer),
            verts, normals, h.UV, skinIndex, skinWeight, h.T, "helicopter " + part + " on " + rig.Names[0] + ", " + obj + " " + scene, 3);
    }
}
