// The pictures shown over the screen when a player is hurt (level129's UIHurtEffect): the broken
// glass of a thrown object, the ring of teeth of a bite, the claws, scars, whips, stings, slime and
// electric shocks, and the red smoke round the screen's edge. Their layout, colours and timing are
// readable in level129; the pictures were in five lost atlases (sharedassets130 130-134). They are
// drawn here after the cabinet's videos: with one player the game shows them through its `Together`
// group (1.549 times larger, centred), which gives the sprites' pixels in the video.
// `_0` sprites are the red set, `_1` the green one (the operator's hit colour).
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Globalization;
using System.Linq;

public static partial class MonsterEyeRebuild
{
    /// A colour set of the hurt pictures: the dark rim, the body, the hot core (0..1).
    sealed class HurtInk { public double[] Rim, Body, Core; }
    static readonly HurtInk HurtRed = new HurtInk { Rim = new[] { 0.62, 0.05, 0.02 }, Body = new[] { 1.0, 0.27, 0.12 }, Core = new[] { 1.0, 0.93, 0.88 } };
    static readonly HurtInk HurtGreen = new HurtInk { Rim = new[] { 0.03, 0.30, 0.04 }, Body = new[] { 0.16, 0.86, 0.10 }, Core = new[] { 0.80, 1.0, 0.72 } };

    // ---- noise ----

    static double HurtHash(int x, int y, int seed)
    {
        unchecked
        {
            uint h = (uint)(x * 374761393 + y * 668265263 + seed * 1274126177);
            h = (h ^ (h >> 13)) * 1274126177u;
            return ((h ^ (h >> 16)) & 0xFFFFFF) / 16777216.0;
        }
    }

    /// Smooth noise, 0..1, one cell a unit.
    static double HurtNoise(double x, double y, int seed)
    {
        int ix = (int)Math.Floor(x), iy = (int)Math.Floor(y);
        double a = x - ix, b = y - iy;
        a = a * a * (3 - 2 * a); b = b * b * (3 - 2 * b);
        return (HurtHash(ix, iy, seed) * (1 - a) + HurtHash(ix + 1, iy, seed) * a) * (1 - b)
            + (HurtHash(ix, iy + 1, seed) * (1 - a) + HurtHash(ix + 1, iy + 1, seed) * a) * b;
    }

    static double HurtCloud(double x, double y, int seed, int octaves = 5)
    {
        double sum = 0, weight = 0.5, total = 0;
        for (int i = 0; i < octaves; i++, x *= 2.03, y *= 2.03, weight *= 0.55)
        {
            sum += weight * HurtNoise(x, y, seed + i);
            total += weight;
        }
        return sum / total;
    }

    static double Clamp1(double v) { return v < 0 ? 0 : v > 1 ? 1 : v; }
    static double Ramp(double a, double b, double v) { v = Clamp1((v - a) / (b - a)); return v * v * (3 - 2 * v); }
    static double[] Blend3(double[] a, double[] b, double t) { return new[] { a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t }; }

    /// A sprite computed pixel by pixel: `paint(x, y, out)` gives r, g, b, a (0..1), top row first.
    static HudSprite Computed(string name, int w, int h, Action<double, double, double[]> paint)
    {
        var px = new byte[w * h * 4];
        System.Threading.Tasks.Parallel.For(0, h, y =>
        {
            var c = new double[4];
            for (int x = 0; x < w; x++)
            {
                c[0] = c[1] = c[2] = c[3] = 0;
                paint(x + 0.5, y + 0.5, c);
                int o = (y * w + x) * 4;
                for (int k = 0; k < 4; k++) px[o + k] = (byte)Math.Round(255 * Clamp1(c[k]));
            }
        });
        return new HudSprite { Name = name, W = w, H = h, Rgba = px };
    }

    // ---- claws, scars, whips: a torn stroke ----

    /// The stroke's paint at `u` (0..1 across it) and `v` (along it, from its blunt end): torn
    /// edges, bright strands running along it. `blunt`: one end round (a claw), else both pointed.
    static double HurtStroke(double u, double v, double length, int seed, bool blunt, HurtInk ink, double[] c)
    {
        if (v < 0 || v > 1) return 0;
        double profile = blunt
            ? Math.Sqrt(Clamp1(v / 0.07)) * (0.8 + 0.2 * Ramp(0, 0.3, v)) * (v < 0.42 ? 1 : 1 - 0.93 * Math.Pow((v - 0.42) / 0.58, 1.15))
            : Math.Pow(Math.Sin(Math.PI * Math.Pow(v, 0.92)), 0.75);
        double bend = 0.05 * (HurtNoise(v * 4, 0.5, seed) - 0.5), along = v * length;
        double left = 0.5 + bend - 0.46 * profile * (0.86 + 0.24 * (HurtNoise(along / 26, 1.5, seed) - 0.5) + 0.10 * (HurtNoise(along / 7, 7.5, seed) - 0.5));
        double right = 0.5 + bend + 0.46 * profile * (0.86 + 0.24 * (HurtNoise(along / 30, 3.5, seed) - 0.5) + 0.10 * (HurtNoise(along / 7, 9.5, seed) - 0.5));
        double soft = 0.022, inside = Math.Min(u - left, right - u);
        double alpha = Ramp(-soft, soft, inside);
        if (alpha <= 0) return 0;
        double s = (u - 0.5 - bend) / Math.Max(0.02, 0.8 * profile) + 0.5;
        // the strands: thin across, long along
        double strand = HurtNoise(s * 8 + 0.8 * HurtNoise(along / 90, 2.5, seed), along / 95, seed + 20);
        double fine = HurtNoise(s * 21, along / 55, seed + 40);
        double edge = Clamp1(inside / 0.09);
        double hot = Clamp1((strand * 0.55 + fine * 0.45 - 0.46) * 6) * edge;
        var body = Blend3(ink.Rim, ink.Body, Clamp1(0.25 + 0.95 * edge * (0.15 + 1.1 * fine)));
        var rgb = Blend3(body, ink.Core, hot);
        c[0] = rgb[0]; c[1] = rgb[1]; c[2] = rgb[2]; c[3] = alpha;
        return alpha;
    }

    static HudSprite HurtClaw(string name, int w, int h, int seed, bool blunt, HurtInk ink)
    {
        return Computed(name, w, h, (x, y, c) => HurtStroke(x / w, y / h, h, seed, blunt, ink, c));
    }

    /// The stroke's light (an additive sprite): white-hot along it, in the ink's colour outside.
    static HudSprite HurtClawGlow(string name, int w, int h, int seed, bool blunt, HurtInk ink)
    {
        return Computed(name, w, h, (x, y, c) =>
        {
            double a = HurtStroke(x / w, y / h, h, seed, blunt, ink, c);
            for (int k = 0; k < 3; k++) c[k] = 0.35 * c[k] + 0.35 * ink.Body[k];
            c[3] = 0.8 * a;
        });
    }

    /// The splashed halo round a stroke, white (the widgets tint it blue-green), additive.
    static HudSprite HurtClawHalo(string name, int w, int h, int seed, double lean = 0)
    {
        return Computed(name, w, h, (x, y, c) =>
        {
            double v = y / h, u = x / w - 0.5 - lean * (0.5 - v), wide = 0.30 * Math.Pow(Math.Max(0, Math.Sin(Math.PI * v)), 0.7);
            double n = HurtCloud(x / 30, y / 44, seed);
            double a = Ramp(0.46, 0, Math.Abs(u) + 0.35 * (0.5 - n) - wide * 0.15) * (0.25 + 0.75 * Ramp(0.25, 0.75, n)) * Ramp(0, 0.2, v) * Ramp(1, 0.75, v) * Ramp(0.5, 0.30, Math.Abs(x / w - 0.5));
            c[0] = c[1] = c[2] = 1; c[3] = 0.75 * a;
        });
    }

    // ---- the bite ----

    // the ring of teeth, traced from the cabinet's video (a bite of one of the lower stages, its
    // sprite 393x351 drawn at 1:1): the gum end x,y, the tip x,y, the width
    static readonly double[][] HurtTeeth = new[]
    {
        new[] { 24.0, 103, 55, 162, 24 }, new[] { 50.0, 72, 117, 191, 26 }, new[] { 99.0, 57, 161, 180, 31 }, new[] { 82.0, 81, 121, 142, 20 },
        new[] { 138.0, 9, 177, 121, 30 }, new[] { 191.0, 22, 204, 121, 31 }, new[] { 238.0, 45, 237, 154, 31 }, new[] { 294.0, 50, 266, 128, 26 },
        new[] { 334.0, 99, 291, 152, 26 }, new[] { 377.0, 104, 344, 137, 13 },
        new[] { 22.0, 273, 50, 200, 25 }, new[] { 63.0, 253, 96, 192, 24 }, new[] { 101.0, 276, 133, 209, 27 }, new[] { 137.0, 303, 156, 225, 33 },
        new[] { 190.0, 340, 191, 196, 33 }, new[] { 243.0, 309, 213, 169, 30 }, new[] { 274.0, 295, 264, 220, 23 }, new[] { 310.0, 278, 274, 170, 33 },
        new[] { 335.0, 242, 309, 193, 21 }, new[] { 387.0, 237, 338, 174, 30 },
    };

    /// The tooth covering a point of the 393x351 bite the most: its edge's distance (pixels,
    /// positive inside), `t` from its gum end (0) to its tip (1).
    static double HurtTooth(double x, double y, out double t, out double side, out int which)
    {
        double best = -1e9;
        t = side = 0; which = 0;
        for (int i = 0; i < HurtTeeth.Length; i++)
        {
            double[] p = HurtTeeth[i];
            double dx = p[2] - p[0], dy = p[3] - p[1], len = Math.Sqrt(dx * dx + dy * dy);
            dx /= len; dy /= len;
            double along = (x - p[0]) * dx + (y - p[1]) * dy, across = -(x - p[0]) * dy + (y - p[1]) * dx;
            double v = along / len;
            // the broken gum end, its splinters
            double cut = 7 * (HurtNoise(across / 5.5 + 10 * i, 0.5, 71) - 0.5) + 5 * (HurtNoise(across / 2.2 + 10 * i, 4.5, 72) - 0.5) + 3 * Math.Abs(across) / (p[4] / 2);
            double half = p[4] / 2 * (v < 0.30 ? 0.86 + 0.14 * Ramp(0, 0.3, v) : Math.Pow(Math.Max(0, 1 - (v - 0.30) / 0.72), 0.85));
            half += 1.6 * (HurtNoise(along / 6, i + 0.5, 73) - 0.5);
            double inside = Math.Min(half - Math.Abs(across), Math.Min(along - cut, len - along));
            if (inside <= best) continue;
            best = inside; t = Clamp1(v); side = across / Math.Max(1, half); which = i;
        }
        return best;
    }

    static HudSprite HurtBite(string name, int w, int h, HurtInk ink, bool glow)
    {
        double sx = 393.0 / w, sy = 351.0 / h;
        return Computed(name, w, h, (x, y, c) =>
        {
            double t, side; int which;
            double inside = HurtTooth(x * sx, y * sy, out t, out side, out which);
            if (glow)
            {
                double g = Ramp(-13, 5, inside) * (1 - 0.65 * t);
                for (int k = 0; k < 3; k++) c[k] = 0.75 * ink.Body[k];
                c[3] = 0.5 * g * g;
                return;
            }
            double rim = Ramp(-3.2, -0.6, inside) * Ramp(0.62, 0.30, t), alpha = Ramp(-1, 1, inside) * Ramp(1.06, 0.62, t);
            // enamel: ink at the gum and the edges, white to the tip, long facets
            double facet = HurtNoise(side * 2.6 + 9 * which, t * 2.2, 81);
            double white = Clamp1(Ramp(0.5, 5.5, inside) * (0.80 + 0.5 * t) + 1.6 * (facet - 0.55));
            var rgb = Blend3(Blend3(ink.Rim, ink.Body, Ramp(-0.5, 2.5, inside)), ink.Core, white);
            double a = Math.Max(alpha, 0.8 * rim);
            var o = Blend3(new[] { ink.Rim[0] * 0.35, ink.Rim[1] * 0.35, ink.Rim[2] * 0.35 }, rgb, a > 0 ? alpha / a : 0);
            c[0] = o[0]; c[1] = o[1]; c[2] = o[2]; c[3] = a;
        });
    }

    /// The bite's splash (683x346, additive, tinted blue-green): the teeth's tips and the drops
    /// thrown at the jaw's two corners.
    static HudSprite HurtBiteSplash(string name, int w, int h)
    {
        return Computed(name, w, h, (x, y, c) =>
        {
            // the bite's own pixels: its widget lies 11.7 left of and 18.7 under this one's centre
            double bx = x - 341.5 + 11.7 + 196.5, by = y - 173 + 18.7 + 175.5, t, side; int which;
            double inside = HurtTooth(bx, by, out t, out side, out which);
            double tip = Ramp(-9, 4, inside) * Ramp(0.12, 0.5, t) * (0.8 + 0.4 * (HurtCloud(bx / 14, by / 14, 91) - 0.5));
            double ax = (bx - 196.5) / 196.5, ay = (by - 176) / 176, n = HurtCloud(bx / 17, by / 17, 92), drops = HurtNoise(bx / 7, by / 7, 95);
            double corner = Ramp(0.55, 0.82, Math.Abs(ax)) * Ramp(1.42, 0.95, Math.Abs(ax)) * Ramp(0.62, 0.15, Math.Abs(ay));
            double splash = corner * Math.Max(Ramp(0.46, 0.68, n), 0.8 * Ramp(0.74, 0.90, drops));
            double fade = Ramp(0, 24, x) * Ramp(0, 24, w - x) * Ramp(0, 14, y) * Ramp(0, 14, h - y);
            c[0] = c[1] = c[2] = 1; c[3] = 0.72 * fade * Math.Max(tip, splash);
        });
    }

    // ---- the broken glass ----

    // the cracks, traced from the cabinet's video (the pane against the sky): points of a 895x840
    // area of the 1920x1080 picture, the sprite drawn 1.549 times larger; the first number the
    // width at the start and the end
    static readonly string[] HurtCracks =
    {
        "1 2.6;350,88 368,138 384,185", "1.4 3.4;392,212 418,282 445,352 462,412", "1 3.6;542,35 518,105 490,180 468,245 462,300 460,352 465,410",
        "1 3.8;695,172 655,222 610,272 560,330 535,362", "2.4 1;535,362 520,360 506,353", "1 3.2;672,272 635,304 590,350 545,385 520,415 498,438",
        "1.2 1.8;328,290 352,335 372,361", "1.2 3.8;88,375 190,402 270,422 355,444 400,452 450,465 468,470", "1.6 3.8;210,506 290,504 375,502 420,512",
        "1 3.6;222,606 270,584 330,566 380,552 415,535 430,522", "1 3;328,762 350,722 385,662 408,622 432,582 442,560 436,535",
        "1 2.8;497,742 492,695 490,640 498,600 505,575", "1 2.6;697,715 668,672 654,655 662,612 662,575", "1 3;752,634 700,604 662,578 620,552 585,525 560,512",
        "0.8 3;798,573 720,550 650,520 600,503 578,497", "1 2.8;663,388 620,408 585,428 548,445 520,460", "1 2.4;585,662 575,610 567,582",
        // round the hole, the splinters between the long cracks
        "2.4 1.6;385,662 435,666 492,695", "1.8 2.4;432,605 460,625 490,634 530,645", "1.4 2.6;535,662 530,610 520,560 540,532",
        "3.8 3.8;466,470 440,490 422,512", "3 2.6;424,514 436,535 442,562 452,585 475,608 490,612 500,590 505,575",
        "4.4 4.4;466,470 470,450 485,452 500,440 512,462 530,478 550,482 580,500", "2.6 2.2;580,500 555,512 566,530 548,540",
        "2.2 2;520,560 540,532 560,560 567,582 580,562 588,535", "2 2;398,378 440,408 468,440", "2 1.6;375,440 392,412 410,392",
        "2.4 1.6;372,442 378,480 376,502 385,520 398,548", "1.8 2.6;352,444 352,490", "1.8 1.6;333,508 326,545 326,568", "1.8 1.6;378,552 382,580 408,622",
        "1.8 1.4;408,550 425,590", "2 2;470,395 505,398 512,410 498,440", "1.4 1;470,345 500,350", "2.4 1.4;585,428 590,470 588,490",
        "2 1.6;545,445 555,480", "2 1.4;612,510 620,552", "1.6 1.2;420,440 435,418", "1.4 0.8;590,590 607,606", "1.6 1.6;455,412 470,450",
        "1.6 1.2;480,452 492,402", "1.4 1;500,470 522,440", "1.6 1.2;436,535 408,550", "1.4 1;452,585 432,605",
    };

    static void HurtGlass(Graphics g, float ox, float sx, float sy, Color light, Color dark, float widen)
    {
        // the shadow under each crack first, then the cracks
        for (int pass = dark.A > 0 ? 0 : 1; pass < 2; pass++)
            foreach (string crack in HurtCracks)
            {
                string[] parts = crack.Split(';');
                float[] wide = parts[0].Split(' ').Select(v => float.Parse(v, Inv)).ToArray();
                var pts = parts[1].Split(' ').Select(p => p.Split(',')).Select(p => new PointF((float.Parse(p[0], Inv) - 4) * sx + ox, (float.Parse(p[1], Inv) + 16) * sy)).ToList();
                // small kinks: a crack is never quite straight
                var line = new List<PointF>();
                for (int i = 0; i + 1 < pts.Count; i++)
                {
                    float dx = pts[i + 1].X - pts[i].X, dy = pts[i + 1].Y - pts[i].Y, len = (float)Math.Sqrt(dx * dx + dy * dy);
                    int cuts = Math.Max(1, (int)(len / 9));
                    for (int k = 0; k < cuts; k++)
                    {
                        float t = k / (float)cuts, off = k == 0 ? 0 : 1.3f * (float)(HurtHash((int)pts[i].X + k, (int)pts[i].Y, 51) - 0.5);
                        line.Add(new PointF(pts[i].X + dx * t - dy / len * off, pts[i].Y + dy * t + dx / len * off));
                    }
                }
                line.Add(pts[pts.Count - 1]);
                if (widen > 0)
                {
                    // the glow: one line, no overlaps
                    using (var pen = new Pen(light, 2 + widen) { StartCap = LineCap.Round, EndCap = LineCap.Round, LineJoin = LineJoin.Round })
                        g.DrawLines(pen, line.ToArray());
                    continue;
                }
                for (int i = 0; i + 1 < line.Count; i++)
                {
                    float t = (i + 0.5f) / (line.Count - 1), w = (wide[0] + (wide[1] - wide[0]) * t) * 0.85f + widen;
                    PointF a = line[i], b = line[i + 1];
                    using (var pen = new Pen(pass == 0 ? dark : light, pass == 0 ? w + 1.4f : w) { StartCap = LineCap.Round, EndCap = LineCap.Round })
                        if (pass == 0) g.DrawLine(pen, a.X + 1.1f, a.Y + 1.3f, b.X + 1.1f, b.Y + 1.3f);
                        else g.DrawLine(pen, a, b);
                }
            }
    }

    /// The broken glass (579x542): white cracks, their shadow, the crushed glass by the hole.
    static HudSprite HurtGlassSprite(string name, int w0, int h0)
    {
        return S(name, w0, h0, (g, w, h) =>
        {
            float sx = w / 895f, sy = h / 840f;
            using (var crumb = new SolidBrush(Rgb(255, 255, 255, 85)))
                for (int i = 0; i < 420; i++)
                {
                    double a = HurtHash(i, 1, 61) * 6.2832, r = 52 + 74 * Math.Pow(HurtHash(i, 2, 61), 1.7);
                    // most of it at the upper left and the top
                    if (HurtHash(i, 3, 61) > 0.25 + 0.75 * Clamp1(Math.Cos(a + 2.0))) continue;
                    float s = 0.7f + 1.6f * (float)HurtHash(i, 4, 61), x = (float)((490 + r * Math.Cos(a) - 4) * sx), y = (float)((515 + r * Math.Sin(a) + 16) * sy);
                    g.FillPolygon(crumb, new[] { new PointF(x, y - s), new PointF(x + s, y + s * 0.4f), new PointF(x - s * 0.7f, y + s) });
                }
            HurtGlass(g, 0, sx, sy, Rgb(244, 246, 250, 235), Rgb(30, 32, 40, 120), 0);
        });
    }

    /// Its first moment (514x542, additive): the cracks and the hole glowing in the hit colour.
    static HudSprite HurtGlassGlow(string name, int w0, int h0, HurtInk ink)
    {
        Color c = Rgb((int)(255 * ink.Body[0]), (int)(255 * ink.Body[1]), (int)(255 * ink.Body[2]));
        return S(name, w0, h0, (g, w, h) =>
        {
            float sx = 579f / 895, sy = h / 840f, ox = -35, cx = 486 * sx + ox, cy = 536 * sy;
            Glow(g, new RectangleF(cx - 62, cy - 66, 124, 132), Color.FromArgb(190, c), 0.35f);
            Glow(g, new RectangleF(cx - 200, cy - 200, 400, 400), Color.FromArgb(70, c), 0.05f);
            HurtGlass(g, ox, sx, sy, Color.FromArgb(28, c), Color.Transparent, 9);
            HurtGlass(g, ox, sx, sy, Color.FromArgb(60, c), Color.Transparent, 4.5f);
            HurtGlass(g, ox, sx, sy, Color.FromArgb(120, c), Color.Transparent, 1.5f);
        });
    }

    // ---- stings, slime, lightning, smoke ----

    static HudSprite HurtSting(string name, int w, int h, HurtInk ink, bool glow)
    {
        return Computed(name, w, h, (x, y, c) =>
        {
            double dx = x / w * 2 - 1, dy = y / h * 2 - 1, r = Math.Sqrt(dx * dx + dy * dy), a = Math.Atan2(dy, dx);
            double ragged = 0.42 + 0.44 * Math.Pow(HurtNoise((a + 3.1416) * 3.5, 0.5, 101), 1.8) + 0.10 * (HurtNoise((a + 3.1416) * 11, 2.5, 102) - 0.5);
            ragged *= Ramp(0, 0.12, 3.1416 - Math.Abs(a)) * 0.4 + 0.6;
            if (glow)
            {
                for (int k = 0; k < 3; k++) c[k] = ink.Body[k];
                c[3] = 0.6 * Ramp(1, 0.15, r);
                return;
            }
            double alpha = Ramp(ragged + 0.03, ragged - 0.03, r), hole = Ramp(0.24, 0.17, r), torn = HurtNoise(a * 9, r * 3, 103);
            var rgb = Blend3(Blend3(ink.Rim, ink.Body, Ramp(ragged, ragged - 0.16, r)), ink.Core, Clamp1((torn - 0.42) * 3) * Ramp(ragged, ragged - 0.2, r));
            rgb = Blend3(rgb, new[] { ink.Rim[0] * 0.2, ink.Rim[1] * 0.2, ink.Rim[2] * 0.2 }, hole);
            c[0] = rgb[0]; c[1] = rgb[1]; c[2] = rgb[2]; c[3] = alpha;
        });
    }

    /// The veins spreading from a sting (578x500), or from an electric shock's burn.
    static HudSprite HurtVeins(string name, int w0, int h0, int seed, HurtInk ink, int count, bool glow)
    {
        Func<double[], int, Color> C = (v, a) => Rgb((int)(255 * v[0]), (int)(255 * v[1]), (int)(255 * v[2]), a);
        return S(name, w0, h0, (g, w, h) =>
        {
            var lines = new List<KeyValuePair<PointF[], float>>();
            Action<double, double, double, double, double, int, int> grow = null;
            grow = (x, y, a, len, wide, depth, key) =>
            {
                var pts = new List<PointF> { new PointF((float)x, (float)y) };
                int steps = Math.Max(3, (int)(len / 14));
                for (int i = 1; i <= steps; i++)
                {
                    a += 0.75 * (HurtHash(key, i, seed) - 0.5);
                    x += 14 * Math.Cos(a); y += 14 * Math.Sin(a) * h / w * 1.05;
                    pts.Add(new PointF((float)x, (float)y));
                    if (depth < 3 && HurtHash(key, i, seed + 1) < 0.26)
                        grow(x, y, a + (HurtHash(key, i, seed + 2) < 0.5 ? -0.7 : 0.7), len * (1 - i / (double)steps) * 0.75, wide * 0.6, depth + 1, key * 31 + i);
                }
                lines.Add(new KeyValuePair<PointF[], float>(pts.ToArray(), (float)wide));
            };
            for (int i = 0; i < count; i++)
                grow(w / 2.0, h / 2.0, 6.2832 * (i + 0.7 * HurtHash(i, 0, seed)) / count, w * (0.30 + 0.17 * HurtHash(i, 1, seed)), 4.2, 0, i + 1);
            foreach (var pass in glow
                ? new[] { new { W = 12f, C = C(ink.Body, 24) }, new { W = 6f, C = C(ink.Body, 60) }, new { W = 1f, C = C(ink.Core, 170) } }
                : new[] { new { W = 3f, C = C(ink.Rim, 130) }, new { W = 0.8f, C = C(ink.Body, 235) }, new { W = -1.4f, C = C(ink.Core, 220) } })
                foreach (var line in lines)
                    for (int i = 0; i + 1 < line.Key.Length; i++)
                    {
                        float wide = line.Value * (1 - 0.8f * i / line.Key.Length) + pass.W;
                        if (wide < 0.4f) continue;
                        using (var pen = new Pen(pass.C, wide) { StartCap = LineCap.Round, EndCap = LineCap.Round })
                            g.DrawLine(pen, line.Key[i], line.Key[i + 1]);
                    }
        });
    }

    /// Slime on the screen: drops run together, lit from above (the widgets tint it).
    static HudSprite HurtSlime(string name, int w, int h, int seed, int drops)
    {
        var at = Enumerable.Range(0, drops).Select(i =>
        {
            double a = 6.2832 * HurtHash(i, 0, seed), r = i == 0 ? 0 : 0.80 * Math.Sqrt(HurtHash(i, 1, seed));
            return new[] { w * (0.5 + 0.5 * r * Math.Cos(a)), h * (0.42 + 0.44 * r * Math.Sin(a)), Math.Min(w, h) * (i == 0 ? 0.20 : 0.035 + 0.10 * Math.Pow(HurtHash(i, 2, seed), 1.6)), HurtHash(i, 3, seed) };
        }).ToArray();
        Func<double, double, double> field = (x, y) =>
        {
            double f = 0;
            foreach (var d in at)
            {
                // the runs: a drop drawn out downwards
                double dy = y - d[1], stretch = dy > 0 ? 1 + 2.4 * d[3] * d[3] : 1, dx = (x - d[0]) * (dy > 0 ? 1 + 0.5 * d[3] * dy / d[2] / stretch : 1);
                double q = d[2] * d[2] / (dx * dx + dy * dy / (stretch * stretch) + 0.15 * d[2] * d[2]); f += q * q / (1 + q * q / 3);
            }
            return f * (1 + 0.5 * (HurtCloud(x / 40, y / 40, seed + 9, 2) - 0.5)) + 0.01;
        };
        return Computed(name, w, h, (x, y, c) =>
        {
            double f = field(x, y), edge = Ramp(0, 9, Math.Min(Math.Min(x, w - x), Math.Min(y, h - y)));
            double alpha = Ramp(0.42, 0.56, f) * edge;
            if (alpha <= 0) return;
            double gx = Math.Log(field(x + 1.5, y)) - Math.Log(field(x - 1.5, y)), gy = Math.Log(field(x, y + 1.5)) - Math.Log(field(x, y - 1.5));
            double thick = Ramp(0.5, 2.6, f), slope = 9 * (1 - 0.7 * thick), nx = -gx * slope, ny = -gy * slope, nz = 1 / Math.Sqrt(1 + nx * nx + ny * ny);
            double lit = Clamp1((-0.35 * nx - 0.75 * ny + 0.55) * nz), shine = Math.Pow(lit, 14);
            var rgb = Blend3(new[] { 0.20, 0.27, 0.02 }, new[] { 0.72, 0.86, 0.16 }, 0.25 + 0.75 * lit);
            rgb = Blend3(rgb, new[] { 1.0, 1.0, 0.88 }, 0.9 * shine);
            c[0] = rgb[0]; c[1] = rgb[1]; c[2] = rgb[2]; c[3] = alpha * (0.62 + 0.30 * thick);
        });
    }

    /// Lightning: forked bolts from one side to the other, blue round a white core.
    static HudSprite HurtBolts(string name, int w0, int h0, int seed, double[][] bolts, float wide = 3.4f)
    {
        return S(name, w0, h0, (g, w, h) =>
        {
            var lines = new List<KeyValuePair<List<PointF>, float>>();
            Action<double, double, double, double, float, int, int> bolt = null;
            bolt = (x0, y0, x1, y1, width, depth, key) =>
            {
                var pts = new List<PointF> { new PointF((float)x0, (float)y0), new PointF((float)x1, (float)y1) };
                double off = 0.17 * Math.Sqrt((x1 - x0) * (x1 - x0) + (y1 - y0) * (y1 - y0));
                for (int level = 0; level < 6 && off > 1; level++, off *= 0.54)
                    for (int i = pts.Count - 2; i >= 0; i--)
                    {
                        PointF a = pts[i], b = pts[i + 1];
                        float dx = b.X - a.X, dy = b.Y - a.Y, len = Math.Max(1, (float)Math.Sqrt(dx * dx + dy * dy)), d = (float)(2 * off * (HurtHash(i, level, seed + key) - 0.5));
                        pts.Insert(i + 1, new PointF((a.X + b.X) / 2 - dy / len * d, (a.Y + b.Y) / 2 + dx / len * d));
                    }
                lines.Add(new KeyValuePair<List<PointF>, float>(pts, width));
                for (int k = 0; depth < 2 && k < 4; k++)
                {
                    PointF from = pts[(int)(pts.Count * (0.15 + 0.7 * HurtHash(k, 7, seed + key)))];
                    double a = Math.Atan2(y1 - y0, x1 - x0) + 1.5 * (HurtHash(k, 8, seed + key) - 0.5), len = Math.Sqrt((x1 - x0) * (x1 - x0) + (y1 - y0) * (y1 - y0)) * (0.18 + 0.22 * HurtHash(k, 9, seed + key));
                    bolt(from.X, from.Y, from.X + len * Math.Cos(a), from.Y + len * Math.Sin(a), width * 0.5f, depth + 1, key * 7 + k + 1);
                }
            };
            for (int i = 0; i < bolts.Length; i++)
                bolt(bolts[i][0] * w, bolts[i][1] * h, bolts[i][2] * w, bolts[i][3] * h, wide, 0, 100 * (i + 1));
            foreach (var pass in new[] { new { W = 4.2f, C = Rgb(60, 110, 255, 38) }, new { W = 2.2f, C = Rgb(110, 175, 255, 110) }, new { W = 0.8f, C = Rgb(240, 248, 255, 255) } })
                foreach (var line in lines)
                    using (var pen = new Pen(pass.C, Math.Max(0.9f, line.Value * pass.W)) { LineJoin = LineJoin.Round, StartCap = LineCap.Round, EndCap = LineCap.Round })
                        g.DrawLines(pen, line.Key.ToArray());
        });
    }

    /// A cloud of light (Effect01, Effect02: additive, tinted by their widgets).
    static HudSprite HurtLight(string name, int w, int h, int seed)
    {
        return Computed(name, w, h, (x, y, c) =>
        {
            double dx = x / w * 2 - 1, dy = y / h * 2 - 1, n = HurtCloud(x / w * 4.5, y / h * 4, seed), r = Math.Sqrt(dx * dx + dy * dy) + 0.75 * (0.5 - n);
            c[0] = c[1] = c[2] = 1;
            c[3] = 0.62 * Ramp(0.80, 0.05, r) * Ramp(0.26, 0.66, n) * Ramp(1, 0.75, Math.Max(Math.Abs(dx), Math.Abs(dy)));
        });
    }

    /// A puff of the smoke round the screen when hurt (264x208, many laid along the edges).
    static HudSprite HurtPuff(string name, int w, int h, int seed, double[] dark, double[] bright)
    {
        return Computed(name, w, h, (x, y, c) =>
        {
            double dx = x / w * 2 - 1, dy = y / h * 2 - 1, n = HurtCloud(x / 62, y / 62, seed), r = Math.Sqrt(dx * dx + dy * dy) + 1.25 * (0.5 - n);
            double light = Clamp1((HurtCloud(x / 40 + 7, y / 40, seed + 11) - 0.30) * 2.1);
            var rgb = Blend3(dark, bright, light);
            c[0] = rgb[0]; c[1] = rgb[1]; c[2] = rgb[2];
            c[3] = Ramp(0.92, 0.38, r) * Ramp(1, 0.80, Math.Max(Math.Abs(dx), Math.Abs(dy)));
        });
    }

    /// The boss's cross (Type8): two sets of three claws crossing the whole screen, drawn at half size.
    static HudSprite HurtCross(string name, int w, int h, HurtInk ink, int what)
    {
        // the strokes: from x,y to x,y (0..1), the width
        double[][] strokes =
        {
            new[] { 0.10, 0.02, 0.72, 0.90, 0.075 }, new[] { 0.24, 0.00, 0.86, 0.98, 0.095 }, new[] { 0.42, 0.02, 0.95, 0.84, 0.070 },
            new[] { 0.62, 0.02, 0.05, 0.86, 0.070 }, new[] { 0.80, 0.00, 0.16, 0.98, 0.095 }, new[] { 0.94, 0.05, 0.34, 0.94, 0.075 },
        };
        return Computed(name, w, h, (x, y, c) =>
        {
            var one = new double[4];
            double halo = 0;
            for (int i = 0; i < strokes.Length; i++)
            {
                double[] p = strokes[i];
                double dx = (p[2] - p[0]) * w, dy = (p[3] - p[1]) * h, len = Math.Sqrt(dx * dx + dy * dy), wide = p[4] * w * (what == 2 ? 2.2 : 1);
                dx /= len; dy /= len;
                double along = (x - p[0] * w) * dx + (y - p[1] * h) * dy, across = -(x - p[0] * w) * dy + (y - p[1] * h) * dx + 0.03 * len * Math.Sin(Math.PI * along / len);
                double u = across / wide + 0.5, v = along / len;
                if (u < 0 || u > 1 || v < 0 || v > 1) continue;
                if (what == 2)
                {
                    halo = Math.Max(halo, Ramp(0.5, 0.05, Math.Abs(u - 0.5)) * Math.Sqrt(Math.Sin(Math.PI * v)));
                    continue;
                }
                one[3] = 0;
                double a = HurtStroke(u, v, len * 1.5, 200 + 13 * i, false, ink, one);
                if (a <= 0) continue;
                for (int k = 0; k < 3; k++) c[k] = c[k] * (1 - a) + one[k] * a;
                c[3] = Math.Max(c[3], a);
            }
            if (what == 0) return;
            double n = HurtCloud(x / 24, y / 24, 230);
            double[] tint = what == 1 ? ink.Body : new[] { 0.16, 0.62, 0.66 };
            for (int k = 0; k < 3; k++) c[k] = tint[k];
            c[3] = what == 1 ? 0.55 * c[3] : 0.7 * halo * Ramp(0.34, 0.66, n);
        });
    }

    /// The five lost atlases' sprites. The largest are drawn at half size, their widgets stretch them.
    static void HurtSprites(Dictionary<string, List<HudSprite>> c)
    {
        var inks = new[] { HurtRed, HurtGreen };
        var main = new List<HudSprite> { HurtGlassSprite("DamageGlass", 579, 542) };
        var cross = new List<HudSprite>();
        var bolts = new List<HudSprite>
        {
            HurtBolts("Lightning01", 500, 397, 301, new[] { new[] { 0.02, 0.95, 0.96, 0.08 }, new[] { 0.02, 0.98, 0.70, 0.62 } }),
            HurtBolts("Lightning02", 498, 361, 302, new[] { new[] { 0.02, 0.04, 0.95, 0.85 }, new[] { 0.03, 0.04, 0.55, 0.92 } }),
            HurtBolts("Lightning_a01", 590, 560, 303, Enumerable.Range(0, 7).Select(i => new[] { 0.5, 0.5, 0.5 + 0.44 * Math.Cos(i * 0.9 + 0.2), 0.5 + 0.44 * Math.Sin(i * 0.9 + 0.2) }).ToArray(), 2.6f),
            HurtBolts("Lightning_a02", 422, 645, 304, new[] { new[] { 0.45, 0.02, 0.55, 0.97 }, new[] { 0.60, 0.05, 0.30, 0.90 } }, 2.8f),
            HurtBolts("Lightning_a03", 440, 415, 305, Enumerable.Range(0, 9).Select(i => new[] { 0.5 + 0.12 * Math.Cos(i * 0.7), 0.5 + 0.12 * Math.Sin(i * 0.7), 0.5 + 0.47 * Math.Cos(i * 0.7), 0.5 + 0.47 * Math.Sin(i * 0.7) }).ToArray(), 1.8f),
        };
        var burn = new List<HudSprite>();
        var light = new List<HudSprite>
        {
            HurtLight("Effect01", 260, 240, 401), HurtLight("Effect02", 300, 212, 402), HurtBiteSplash("DamageBite_Boss_Effect", 683, 346),
            HurtClawHalo("DamageScar_Effect", 202, 436, 411, 0),
        };
        for (int i = 0; i < 2; i++)
        {
            var ink = inks[i];
            string n = "_" + i;
            main.Add(HurtBite("DamageBite" + n, 393, 351, ink, false));
            main.Add(HurtClaw("DamageScratch_Left" + n, 74, 488, 11, true, ink));
            main.Add(HurtClaw("DamageScratch_Middle" + n, 68, 607, 12, true, ink));
            main.Add(HurtClaw("DamageScratch_Right" + n, 61, 364, 13, true, ink));
            main.Add(HurtClaw("DamageScar" + n, 108, 816, 14, false, ink));
            main.Add(HurtSting("DamageSting" + n, 143, 152, ink, false));
            // the whip: a stroke lying down
            main.Add(Computed("DamageWhip" + n, 548, 79, (x, y, p) => HurtStroke(y / 79, x / 548, 548, 15, false, ink, p)));
            cross.Add(HurtCross("DamageScratch_Cross" + n, 600, 451, ink, 0));
            cross.Add(HurtCross("DamageScratch_Extra" + n, 549, 395, ink, 1));
            cross.Add(HurtCross("DamageScratch_Effect" + n, 548, 425, ink, 2));
            burn.Add(HurtVeins("DamageSting2" + n, 578, 500, 311, ink, 9, false));
            burn.Add(HurtVeins("DamageElectricShock_Cross" + n, 499, 736, 312, ink, 7, false));
            burn.Add(HurtVeins("DamageElectricShock_Effect" + n, 394, 641, 313, ink, 8, true));
            light.Add(HurtGlassGlow("DamageGlass_Extra" + n, 514, 542, ink));
            light.Add(HurtBite("DamageBite_Boss" + n, 430, 396, ink, true));
            light.Add(HurtClawGlow("DamageScratch_Left_Extra" + n, 74, 488, 11, true, ink));
            light.Add(HurtClawGlow("DamageScratch_Middle_Extra" + n, 68, 607, 12, true, ink));
            light.Add(HurtClawGlow("DamageScratch_Right_Extra" + n, 61, 364, 13, true, ink));
            light.Add(HurtClawHalo("DamageScratch_Left_Effect" + n, 116, 617, 421));
            light.Add(HurtClawHalo("DamageScratch_Middle_Effect" + n, 138, 734, 422));
            light.Add(HurtClawHalo("DamageScratch_Right_Effect" + n, 95, 451, 423));
            light.Add(HurtClawGlow("DamageScar_Boss" + n, 108, 816, 14, false, ink));
            light.Add(HurtSting("DamageSting_Extra" + n, 174, 184, ink, true));
            light.Add(Computed("DamageWhip_Boss" + n, 394, 62, (x, y, p) => { double a = HurtStroke(y / 62, x / 394, 394, 15, false, ink, p); p[3] = 0.7 * a; }));
            light.Add(HurtVeins("DamageElectricShock_Extra" + n, 253, 391, 312, ink, 7, true));
        }
        foreach (int i in new[] { 1, 2, 3, 4 })
            main.Add(HurtPuff("Red_0" + i, 264, 208, 440 + 5 * i, i < 3 ? new[] { 0.52, 0.03, 0.03 } : new[] { 0.02, 0.17, 0.03 }, i < 3 ? new[] { 0.90, 0.13, 0.09 } : new[] { 0.16, 0.50, 0.05 }));
        main.Add(HurtSlime("DamageMucus1", 664, 457, 501, 26));
        main.Add(HurtSlime("DamageMucus2", 395, 431, 502, 16));
        main.Add(HurtSlime("DamageMucus3", 448, 318, 503, 16));
        c["sharedassets130.assets:130"] = main;
        c["sharedassets130.assets:131"] = cross;
        c["sharedassets130.assets:132"] = bolts;
        c["sharedassets130.assets:133"] = burn;
        c["sharedassets130.assets:134"] = light;
    }

    /// `--hurt <out.png>`: the hurt pictures on a grey ground, to look at.
    static int HurtPreviews(string path)
    {
        var c = new Dictionary<string, List<HudSprite>>();
        HurtSprites(c);
        foreach (var kv in c)
        {
            List<int[]> at;
            int height = Pack(kv.Value.Select(s => new[] { s.W, s.H }).ToList(), 2048, out at);
            using (var bmp = new Bitmap(2048, height))
            {
                using (var g = Graphics.FromImage(bmp)) g.Clear(kv.Key.EndsWith("134") ? Color.Black : Rgb(110, 120, 135));
                for (int i = 0; i < at.Count; i++)
                {
                    var s = kv.Value[i];
                    byte[] px = s.Rgba ?? Paint(s);
                    using (var one = new Bitmap(s.W, s.H, System.Drawing.Imaging.PixelFormat.Format32bppArgb))
                    {
                        for (int y = 0; y < s.H; y++)
                            for (int x = 0; x < s.W; x++)
                            {
                                int o = (y * s.W + x) * 4;
                                one.SetPixel(x, y, Color.FromArgb(px[o + 3], px[o], px[o + 1], px[o + 2]));
                            }
                        using (var g = Graphics.FromImage(bmp)) g.DrawImageUnscaled(one, at[i][0], at[i][1]);
                    }
                }
                bmp.Save(path.Replace(".png", "-" + kv.Key.Split(':')[1] + ".png"));
                Console.WriteLine("{0}: {1} sprites, 2048x{2}", kv.Key, kv.Value.Count, height);
            }
        }
        return 0;
    }
}
