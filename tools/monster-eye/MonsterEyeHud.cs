// Monster Eye 5D: the lost NGUI atlases and fonts of the HUD, drawn again (docs/IMPLEMENTATION.md,
// Monster Eye 5D, "HUD atlases and fonts"). Part of MonsterEyeRebuild (build.sh compiles both).
//
// The HUD's widgets are whole in the readable scenes (level128..130, resources.assets): only
// their pictures were lost, in encrypted sharedassets129..131 (each NGUI atlas: a UIAtlas
// MonoBehaviour, its material and its texture; each NGUI font: a UIFont, its material and its
// texture). lost-objects.tsv's `atlas` rows name the atlases written again, `font` rows the
// fonts. The sprites are drawn here with System.Drawing (mono's libgdiplus) after the cabinet's
// videos, at their widgets' sizes; each font is a bitmap font made from a free system font
// (Noto Sans CJK, DejaVu Sans: SIL OFL / Bitstream Vera licences) with the characters the
// readable labels use.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Drawing.Text;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;

public static partial class MonsterEyeRebuild
{
    /// A sprite of a lost atlas: its name, its size in pixels (the widget's: NGUI's
    /// MakePixelPerfect sizes a widget to its sprite) and its painter. Big plain sprites are drawn
    /// smaller: the widgets stretch them.
    sealed class HudSprite
    {
        public string Name;
        public int W, H;
        public Action<Graphics, int, int> Paint;
        /// a block of other sprites drawn as one picture (the weak point ring's): their rects
        /// inside it
        public byte[] Rgba;
        public Dictionary<string, int[]> Children;
    }

    // ---- painting helpers ----

    static readonly Dictionary<string, FontFamily> families = new Dictionary<string, FontFamily>();

    /// A font family through fontconfig (build.sh adds the game folder's fonts/ to it, so the
    /// HUD's fonts need not be installed); the generic sans serif when it has none.
    static FontFamily Family(string name, FontStyle style = FontStyle.Bold)
    {
        FontFamily f;
        string key = name + "/" + style;
        if (families.TryGetValue(key, out f))
            return f;
        try { f = new FontFamily(name); }
        catch (ArgumentException)
        {
            Console.Error.WriteLine("warning: font {0} not installed, the HUD uses the generic sans serif", name);
            f = FontFamily.GenericSansSerif;
        }
        families[key] = f;
        return f;
    }

    const string Latin = "DejaVu Sans", Cjk = "Noto Sans CJK TC";

    static Color Rgb(int r, int g, int b, int a = 255) { return Color.FromArgb(a, r, g, b); }

    /// A text outline (GraphicsPath) fitted into a rectangle: as tall as it allows, narrowed to
    /// its width, stretched by `wide` (the cabinet's extended display font), aligned by `align`
    /// (-1 left, 0 centre, 1 right).
    static GraphicsPath TextPath(string s, RectangleF r, string family = Latin, FontStyle style = FontStyle.Bold, float wide = 1.15f, int align = 0, float italic = 0)
    {
        var p = new GraphicsPath();
        var fmt = new StringFormat(StringFormat.GenericTypographic) { FormatFlags = StringFormatFlags.MeasureTrailingSpaces };
        p.AddString(s, Family(family, style), (int)style, 100, new PointF(0, 0), fmt);
        RectangleF b = p.GetBounds();
        if (b.Width <= 0 || b.Height <= 0)
            return p;
        float k = Math.Min(r.Height / b.Height, r.Width / (b.Width * wide));
        float w = b.Width * wide * k, h = b.Height * k;
        float x = align < 0 ? r.X : align > 0 ? r.Right - w : r.X + (r.Width - w) / 2;
        float y = r.Y + (r.Height - h) / 2;
        var m = new Matrix();
        m.Translate(x, y);
        m.Shear(-italic, 0);
        m.Scale(wide * k, k);
        m.Translate(-b.X, -b.Y);
        p.Transform(m);
        return p;
    }

    /// Text drawn with a vertical gradient, an outline and a soft shadow.
    static void Text(Graphics g, string s, RectangleF r, Color top, Color bottom, Color outline, float outlineWidth,
        string family = Latin, float wide = 1.15f, int align = 0, float italic = 0, FontStyle style = FontStyle.Bold)
    {
        var p = TextPath(s, r, family, style, wide, align, italic);
        RectangleF b = p.GetBounds();
        if (b.Height <= 0)
            return;
        if (outlineWidth > 0)
            using (var pen = new Pen(outline, outlineWidth * 2) { LineJoin = LineJoin.Round })
                g.DrawPath(pen, p);
        using (var br = new LinearGradientBrush(new RectangleF(b.X, b.Y - 1, b.Width + 1, b.Height + 2), top, bottom, LinearGradientMode.Vertical))
            g.FillPath(br, p);
    }

    /// A horizontal bar's outline: `left` and `right` say each end's shape (0 square, 1 rounded,
    /// 2 slanted with its top further out, 3 slanted with its bottom further out).
    static GraphicsPath Bar(RectangleF r, int left, int right)
    {
        float h = r.Height, s = h * 0.8f;
        var p = new GraphicsPath();
        // top edge left to right, right end, bottom edge right to left, left end
        float tl = left == 2 ? r.Left : left == 3 ? r.Left + s : left == 1 ? r.Left + h / 2 : r.Left;
        float bl = left == 2 ? r.Left + s : left == 3 ? r.Left : left == 1 ? r.Left + h / 2 : r.Left;
        float tr = right == 2 ? r.Right : right == 3 ? r.Right - s : right == 1 ? r.Right - h / 2 : r.Right;
        float br = right == 2 ? r.Right - s : right == 3 ? r.Right : right == 1 ? r.Right - h / 2 : r.Right;
        p.AddLine(tl, r.Top, tr, r.Top);
        if (right == 1)
            p.AddArc(r.Right - h, r.Top, h, h, -90, 180);
        else
            p.AddLine(tr, r.Top, br, r.Bottom);
        p.AddLine(br, r.Bottom, bl, r.Bottom);
        if (left == 1)
            p.AddArc(r.Left, r.Top, h, h, 90, 180);
        else
            p.AddLine(bl, r.Bottom, tl, r.Top);
        p.CloseFigure();
        return p;
    }

    static void Fill(Graphics g, GraphicsPath p, Color top, Color bottom)
    {
        RectangleF b = p.GetBounds();
        using (var br = new LinearGradientBrush(new RectangleF(b.X, b.Y - 1, b.Width + 1, b.Height + 2), top, bottom, LinearGradientMode.Vertical))
            g.FillPath(br, p);
    }

    static void Stroke(Graphics g, GraphicsPath p, Color c, float width)
    {
        using (var pen = new Pen(c, width) { LineJoin = LineJoin.Round })
            g.DrawPath(pen, p);
    }

    /// A gauge's glass: a gradient fill and a white gloss over its top third.
    static void Gauge(Graphics g, RectangleF r, int left, int right, Color top, Color middle, Color bottom)
    {
        var p = Bar(r, left, right);
        using (var br = new LinearGradientBrush(new RectangleF(r.X, r.Y - 1, r.Width, r.Height + 2), top, bottom, LinearGradientMode.Vertical))
        {
            br.InterpolationColors = new ColorBlend { Colors = new[] { top, middle, bottom }, Positions = new[] { 0f, 0.45f, 1f } };
            g.FillPath(br, p);
        }
        var gloss = Bar(new RectangleF(r.X + r.Height * 0.3f, r.Y + r.Height * 0.12f, r.Width - r.Height * 0.6f, r.Height * 0.3f), 1, 1);
        using (var br = new LinearGradientBrush(gloss.GetBounds(), Rgb(255, 255, 255, 150), Rgb(255, 255, 255, 20), LinearGradientMode.Vertical))
            g.FillPath(br, gloss);
    }

    /// A soft glow: an ellipse fading from `c` at its centre (`core` of the radius full) out.
    static void Glow(Graphics g, RectangleF r, Color c, float core = 0.2f)
    {
        var p = new GraphicsPath();
        p.AddEllipse(r);
        using (var br = new PathGradientBrush(p))
        {
            br.CenterColor = c;
            br.SurroundColors = new[] { Color.FromArgb(0, c) };
            br.Blend = new Blend { Factors = new[] { 0f, 0.35f, 1f, 1f }, Positions = new[] { 0f, 0.5f, 1f - core, 1f } };
            g.FillPath(br, p);
        }
    }

    /// A band fading out at both ends (the credits' and continue screens' backgrounds).
    static void Band(Graphics g, int w, int h, Color c, float fade = 0.25f)
    {
        using (var br = new LinearGradientBrush(new RectangleF(-1, 0, w + 2, h), c, c, LinearGradientMode.Horizontal))
        {
            br.InterpolationColors = new ColorBlend
            {
                Colors = new[] { Color.FromArgb(0, c), c, c, Color.FromArgb(0, c) },
                Positions = new[] { 0f, fade, 1 - fade, 1f }
            };
            g.FillRectangle(br, 0, 0, w, h);
        }
    }

    /// The cabinet's round S (start) button.
    static void StartButton(Graphics g, RectangleF r)
    {
        var p = new GraphicsPath();
        p.AddEllipse(r);
        Fill(g, p, Rgb(120, 200, 255), Rgb(20, 80, 200));
        Stroke(g, p, Rgb(230, 245, 255), Math.Max(1.5f, r.Width / 14));
        Text(g, "S", new RectangleF(r.X + r.Width * 0.25f, r.Y + r.Height * 0.2f, r.Width * 0.5f, r.Height * 0.6f), Color.White, Rgb(220, 235, 255), Rgb(10, 40, 120), Math.Max(1, r.Width / 24), Latin, 1f);
    }

    static HudSprite S(string name, int w, int h, Action<Graphics, int, int> paint) { return new HudSprite { Name = name, W = w, H = h, Paint = paint }; }

    /// Ten digit sprites `<prefix>0`..`<prefix>9`.
    static IEnumerable<HudSprite> Digits(string prefix, int w, int h, Color top, Color bottom, Color outline, float outlineWidth, float wide = 1.15f, float italic = 0)
    {
        for (int d = 0; d < 10; d++)
        {
            string s = d.ToString();
            yield return S(prefix + s, w, h, (g, W, H) => Text(g, s, new RectangleF(outlineWidth + 1, outlineWidth + 1, W - 2 * outlineWidth - 2, H - 2 * outlineWidth - 2), top, bottom, outline, outlineWidth, Latin, wide, 0, italic));
        }
    }

    /// A plain sprite of one colour, drawn small (its widgets stretch it).
    static HudSprite Plain(string name, Color c) { return S(name, 8, 8, (g, w, h) => { using (var b = new SolidBrush(c)) g.FillRectangle(b, 0, 0, w, h); }); }

    /// A text sprite: the words fitted in the sprite with the cabinet's white lettering.
    static HudSprite Words(string name, int w, int h, string text, float margin = 0.15f, int align = 0)
    {
        return S(name, w, h, (g, W, H) => Text(g, text, new RectangleF(3, H * margin, W - 6, H * (1 - 2 * margin)), Color.White, Rgb(205, 215, 230), Rgb(15, 25, 45, 220), Math.Max(1.5f, H / 22f), Latin, 1.1f, align));
    }

    // ---- the atlases' sprites ----

    /// The sprites of each lost atlas (`<file>:<path id>`), after both cabinet videos. Names the
    /// readable widgets give an atlas and this table lacks stay undrawn (UIAtlas.GetSprite: null).
    static Dictionary<string, List<HudSprite>> HudCatalogue()
    {
        var c = new Dictionary<string, List<HudSprite>>();
        Color blue = Rgb(70, 150, 255), paleBlue = Rgb(160, 210, 255), dark = Rgb(12, 18, 32, 200);

        // sharedassets129:58, the battle HUD: the score plates (UIBattleScore), life and energy
        // gauges and the boss's life (UIHpEnergyLv), the energy blast's S button, the weak
        // point ring's bars and triangles (WeakRingAtlas())
        var hud = new List<HudSprite>();
        hud.AddRange(Digits("", 47, 42, Color.White, Rgb(200, 210, 225), Rgb(20, 45, 110), 2.2f, 1.05f));
        // the plate behind the digits: dark glass fading out at its ends
        hud.Add(S("Score_Bottom", 367, 60, (g, w, h) =>
        {
            var p = Bar(new RectangleF(2, 10, w - 4, h - 20), 0, 2);
            using (var br = new LinearGradientBrush(new RectangleF(0, 0, w, h), dark, dark, LinearGradientMode.Horizontal))
            {
                br.InterpolationColors = new ColorBlend { Colors = new[] { Rgb(12, 18, 32, 60), Rgb(12, 18, 32, 190), Rgb(12, 18, 32, 190) }, Positions = new[] { 0f, 0.3f, 1f } };
                g.FillPath(br, p);
            }
        }));
        // the plate's outline (rounded at its outer end, slanted at the inner one) and the
        // blue tag behind SCORE
        hud.Add(S("Score_Bottom2", 431, 46, (g, w, h) =>
        {
            var tag = Bar(new RectangleF(4, 6, 118, h - 12), 1, 3);
            using (var br = new LinearGradientBrush(new RectangleF(0, 0, 124, h), Rgb(40, 110, 230, 230), Rgb(40, 110, 230, 0), LinearGradientMode.Horizontal))
                g.FillPath(br, tag);
            var p = Bar(new RectangleF(3, 4, w - 6, h - 8), 1, 2);
            Stroke(g, p, Rgb(60, 130, 255, 120), 5);
            Stroke(g, p, paleBlue, 2);
        }));
        hud.Add(S("Score_Text", 60, 10, (g, w, h) => Text(g, "SCORE", new RectangleF(1, 0.5f, w - 2, h - 1), Rgb(230, 240, 255), Rgb(190, 210, 240), Color.Empty, 0, Latin, 1.1f)));
        // the life gauges: player 1's blue, slanted at its outer (left) end; player 2's pink,
        // the same mirrored (its widget is not, the frames behind it are)
        hud.Add(S("Player_L_HP", 670, 34, (g, w, h) => Gauge(g, new RectangleF(1, 1, w - 2, h - 2), 2, 1, Rgb(150, 230, 255), Rgb(40, 150, 245), Rgb(15, 80, 210))));
        hud.Add(S("Player_R_HP", 670, 34, (g, w, h) => Gauge(g, new RectangleF(1, 1, w - 2, h - 2), 1, 2, Rgb(255, 190, 235), Rgb(245, 110, 200), Rgb(215, 50, 150))));
        // the life just lost (white, tinted red)
        hud.Add(S("Player_HP_Damage", 668, 34, (g, w, h) => Fill(g, Bar(new RectangleF(1, 1, w - 2, h - 2), 2, 1), Color.White, Rgb(220, 220, 220))));
        // the red glow of low life (tinted)
        hud.Add(S("Player_HP_Damage_Danger", 706, 68, (g, w, h) =>
        {
            for (int k = 0; k < 10; k++)
                Stroke(g, Bar(new RectangleF(18 + k * 0.4f, 17 + k * 0.4f, w - 36 - k * 0.8f, h - 34 - k * 0.8f), 2, 1), Rgb(255, 255, 255, 22), 30 - k * 3);
            Fill(g, Bar(new RectangleF(18, 17, w - 36, h - 34), 2, 1), Rgb(255, 255, 255, 170), Rgb(255, 255, 255, 120));
        }));
        // the gauge's frame: dark glass and a metal rim
        hud.Add(S("Player_L_HPBottom", 706, 60, (g, w, h) =>
        {
            var p = Bar(new RectangleF(4, 4, w - 8, 44), 2, 1);
            Fill(g, p, Rgb(25, 28, 38, 235), Rgb(10, 12, 20, 235));
            Stroke(g, p, Rgb(110, 115, 130), 5);
            Stroke(g, p, Rgb(225, 228, 235), 2);
        }));
        // the coloured wing behind the frame's ends
        hud.Add(S("Player_L_Bottom", 730, 66, (g, w, h) =>
        {
            var p = Bar(new RectangleF(2, 8, w - 4, h - 22), 2, 2);
            Fill(g, p, Rgb(70, 130, 230, 230), Rgb(25, 60, 160, 230));
            Stroke(g, p, Rgb(160, 200, 255), 2);
        }));
        // the energy gauge: a dark tube, three glowing segments (one per 100 EP) and the rail
        // over them (caps and separators, open in the middle)
        hud.Add(S("Player_Energy_Bottom", 578, 24, (g, w, h) => Gauge(g, new RectangleF(1, 3, w - 2, h - 6), 0, 0, Rgb(80, 85, 95), Rgb(35, 38, 46), Rgb(20, 22, 28))));
        hud.Add(S("Player_energy", 183, 22, (g, w, h) =>
        {
            Glow(g, new RectangleF(-10, -6, w + 20, h + 12), Rgb(255, 240, 150, 160), 0.5f);
            Gauge(g, new RectangleF(1, 5, w - 2, h - 10), 1, 1, Rgb(255, 255, 245), Rgb(255, 250, 200), Rgb(240, 210, 70));
        }));
        hud.Add(S("Player_Energy_Frame", 621, 40, (g, w, h) =>
        {
            var tube = Bar(new RectangleF(16, 12, w - 32, 16), 0, 0);
            Stroke(g, tube, Rgb(150, 155, 165), 2.5f);
            Action<float, float> cap = (x, cw) =>
            {
                var p = Bar(new RectangleF(x, 9, cw, 22), 1, 1);
                Fill(g, p, Rgb(235, 238, 245), Rgb(90, 95, 110));
                Stroke(g, p, Rgb(60, 62, 70), 1);
            };
            cap(2, 22);
            cap(w - 24, 22);
            float seg = (w - 32) / 3f;
            cap(16 + seg - 4, 8);
            cap(16 + 2 * seg - 4, 8);
        }));
        // the boss's life across the top
        hud.Add(S("Boss_HP_bottom", 969, 51, (g, w, h) =>
        {
            var p = Bar(new RectangleF(3, 9, w - 6, h - 18), 1, 1);
            Fill(g, p, Rgb(60, 62, 72, 235), Rgb(25, 26, 32, 235));
            Stroke(g, p, Rgb(200, 202, 210), 2.5f);
        }));
        hud.Add(S("Boss_HP", 947, 27, (g, w, h) => Gauge(g, new RectangleF(1, 2, w - 2, h - 4), 1, 1, Rgb(240, 200, 255), Rgb(205, 130, 245), Rgb(150, 70, 210))));
        hud.Add(S("Boss_HP_Damage", 947, 27, (g, w, h) => Fill(g, Bar(new RectangleF(1, 2, w - 2, h - 4), 1, 1), Color.White, Rgb(225, 225, 225))));
        hud.Add(S("Boss_HP_deco", 945, 27, (g, w, h) =>
        {
            var p = Bar(new RectangleF(1, 2, w - 2, h - 4), 1, 1);
            Stroke(g, p, Rgb(255, 255, 255, 90), 1.5f);
        }));
        // the energy blast's hint: the S button and its glow
        hud.Add(S("EnergyBar", 193, 190, (g, w, h) => StartButton(g, new RectangleF(w * 0.18f, h * 0.18f, w * 0.64f, h * 0.64f))));
        hud.Add(S("EnergyBar2", 193, 192, (g, w, h) => Glow(g, new RectangleF(4, 4, w - 8, h - 8), Rgb(120, 200, 255, 200), 0.3f)));
        c["sharedassets129.assets:58"] = hud;

        // sharedassets129:59, the HUD's glows: the energy gauge's flashes, the weak point ring's
        // glow (WeakRingAtlas()), the results' rank glow
        var glows = new List<HudSprite>();
        glows.Add(S("EnergyBar_UseGlow", 189, 24, (g, w, h) => Glow(g, new RectangleF(0, 0, w, h), Rgb(255, 255, 255, 220), 0.1f)));
        glows.Add(S("EnergyBar_Glow01", 321, 77, (g, w, h) => Glow(g, new RectangleF(0, 0, w, h), Rgb(255, 255, 255, 120), 0.05f)));
        glows.Add(S("EnergyBar_Glow02", 441, 27, (g, w, h) => Glow(g, new RectangleF(0, 0, w, h), Rgb(255, 255, 255, 200), 0.1f)));
        glows.Add(S("EnergyBar_Glow03", 263, 21, (g, w, h) => Glow(g, new RectangleF(0, 0, w, h), Rgb(255, 255, 255, 200), 0.1f)));
        glows.Add(S("Results_Rank_S_Glow", 179, 126, (g, w, h) => Glow(g, new RectangleF(0, 0, w, h), Rgb(255, 240, 180, 200), 0.1f)));
        c["sharedassets129.assets:59"] = glows;

        // sharedassets129:62: the results' rank letters and the black backgrounds
        var ranks = new List<HudSprite>();
        ranks.Add(Plain("Background_black", Color.Black));
        Action<string, string, Color, Color, Color> rank = (name, letter, top, bottom, outline) =>
        {
            ranks.Add(S("Results_Rank_" + name, 348, 204, (g, w, h) => Text(g, letter, new RectangleF(60, 8, w - 120, h - 16), top, bottom, outline, 5, Latin, 1.25f, 0, 0.25f)));
            if (name == "S")
                ranks.Add(S("Results_Rank_S_Bottom", 348, 204, (g, w, h) => Text(g, letter, new RectangleF(60, 8, w - 120, h - 16), Rgb(0, 0, 0, 150), Rgb(0, 0, 0, 150), Rgb(0, 0, 0, 90), 9, Latin, 1.25f, 0, 0.25f)));
        };
        rank("S", "S", Rgb(255, 245, 160), Rgb(235, 150, 20), Rgb(90, 40, 0));
        rank("A", "A", Rgb(255, 170, 140), Rgb(230, 40, 30), Rgb(90, 10, 0));
        rank("B", "B", Rgb(160, 215, 255), Rgb(30, 110, 230), Rgb(5, 30, 90));
        rank("C", "C", Rgb(190, 255, 170), Rgb(40, 190, 50), Rgb(5, 70, 10));
        c["sharedassets129.assets:62"] = ranks;

        // sharedassets130:123..126: the continue screen (UIContinue): its countdown, CONTINUE?,
        // the bands behind, the progress bar of the stage
        var cont = new List<HudSprite>();
        cont.AddRange(Digits("Continue_", 188, 167, Color.White, Rgb(210, 218, 230), Rgb(15, 20, 35, 230), 5, 1.1f));
        cont.Add(S("Continue_continue", 614, 133, (g, w, h) => Text(g, "CONTINUE?", new RectangleF(10, 22, w - 20, h - 44), Color.White, Rgb(210, 218, 230), Rgb(15, 20, 35, 230), 4, Latin, 1.15f)));
        cont.Add(S("Continue_continue_single", 380, 87, (g, w, h) => Text(g, "CONTINUE?", new RectangleF(8, 16, w - 16, h - 32), Color.White, Rgb(210, 218, 230), Rgb(15, 20, 35, 230), 3, Latin, 1.15f)));
        cont.Add(S("Continue_NEW_bottom", 458, 50, (g, w, h) =>
        {
            Band(g, w, h, Rgb(10, 20, 45, 200), 0.2f);
            using (var pen = new Pen(Rgb(90, 160, 255, 200), 1.5f)) { g.DrawLine(pen, w * 0.1f, 1, w * 0.9f, 1); g.DrawLine(pen, w * 0.1f, h - 2, w * 0.9f, h - 2); }
        }));
        cont.Add(S("Continue_NEW_RecoveryBottom", 366, 42, (g, w, h) =>
        {
            var p = Bar(new RectangleF(2, 6, w - 4, h - 12), 1, 1);
            Fill(g, p, Rgb(10, 40, 15, 200), Rgb(0, 20, 5, 200));
            Stroke(g, p, Rgb(120, 230, 90), 1.5f);
        }));
        c["sharedassets130.assets:123"] = cont;
        c["sharedassets130.assets:124"] = new List<HudSprite> { S("Continue_both_BGBottom", 320, 110, (g, w, h) => Band(g, w, h, Rgb(0, 0, 0, 170), 0.15f)) };
        c["sharedassets130.assets:125"] = new List<HudSprite> { S("Continue_NEW_BlackBottom", 464, 88, (g, w, h) => Band(g, w, h, Rgb(0, 0, 0, 175), 0.18f)) };
        var bar = new List<HudSprite>();
        bar.Add(Plain("Background_black", Color.Black));
        bar.Add(S("Continue_ProgressBar_bar2", 908, 22, (g, w, h) => Gauge(g, new RectangleF(0, 6, w, h - 12), 0, 0, Rgb(255, 245, 170), Rgb(255, 200, 60), Rgb(230, 140, 20))));
        // the road from START! to NEXT: a white line ending in an arrow head
        bar.Add(S("Continue_ProgressBar_barMainDeco", 982, 40, (g, w, h) =>
        {
            using (var b = new SolidBrush(Rgb(240, 240, 245)))
            {
                g.FillRectangle(b, 20, h / 2f - 2, w - 60, 4);
                g.FillPolygon(b, new[] { new PointF(w - 42, h / 2f - 9), new PointF(w - 4, h / 2f), new PointF(w - 42, h / 2f + 9) });
            }
        }));
        bar.Add(S("Continue_ProgressBar_Deco", 11, 36, (g, w, h) => { using (var b = new SolidBrush(Rgb(230, 230, 235))) g.FillRectangle(b, 3, 2, w - 6, h - 4); }));
        bar.Add(S("Continue_ProgressBar_roadDeco", 17, 2, (g, w, h) => g.FillRectangle(Brushes.White, 0, 0, w, h)));
        bar.Add(S("Continue_ProgressBar_icon", 106, 96, (g, w, h) =>
        {
            var p = new GraphicsPath();
            p.AddPolygon(new[] { new PointF(w / 2f, h - 4), new PointF(w * 0.22f, h * 0.35f), new PointF(w * 0.78f, h * 0.35f) });
            Fill(g, p, Rgb(255, 240, 160), Rgb(255, 140, 20));
            Stroke(g, p, Rgb(70, 25, 0), 3);
        }));
        c["sharedassets130.assets:126"] = bar;

        // sharedassets130:138..140: the stage results (UIInGameResult): titles, plates, the
        // event ranks
        var res = new List<HudSprite>();
        // the scene lists them 2, 1, 3, 4, 5 for Stages 1-1, 1-2, 3, 4-1, 5
        string[] stages = { "OCEAN PARK", "CHINATOWN", "FOREST TRAIN", "CENTRAL STATION", "ADAM CITY" };
        for (int k = 0; k < stages.Length; k++)
        {
            string s = stages[k];
            res.Add(S("Results_s_Scene_Title" + (k + 1), 457, 115, (g, w, h) => Text(g, s, new RectangleF(6, 26, w - 12, h - 52), Rgb(255, 245, 170), Rgb(240, 160, 20), Rgb(70, 30, 0, 230), 3, Latin, 1.2f)));
        }
        Action<string, int, int, string> label = (name, w0, h0, s) => res.Add(S(name, w0, h0, (g, w, h) => Text(g, s, new RectangleF(4, h * 0.2f, w - 8, h * 0.6f), Color.White, Rgb(210, 215, 225), Rgb(10, 10, 15, 230), 2.5f, Latin, 1.1f)));
        label("Results_s_SceneScore", 184, 55, "SCORE");
        label("Results_s_SceneScore2", 184, 55, "SCORE");
        label("Results_s_Scene_Evaluate", 184, 55, "EVENT RANK");
        label("Results_s_Scene_Evaluate2", 184, 55, "EVENT RANK");
        label("Results_s_Total", 184, 55, "TOTAL");
        label("Results_s_Evaluate", 99, 55, "RANK");
        // the plates: dark riveted metal (labels), worn grey stone (values), the blue total
        Action<string, int, int, Color, Color, int, int> plate = (name, w0, h0, top, bottom, left, right) => res.Add(S(name, w0, h0, (g, w, h) =>
        {
            var p = Bar(new RectangleF(4, h * 0.14f, w - 8, h * 0.72f), left, right);
            Fill(g, p, top, bottom);
            Stroke(g, p, Rgb(60, 60, 66), 5);
            Stroke(g, p, Rgb(215, 210, 205), 2);
            using (var b = new SolidBrush(Rgb(150, 150, 155)))
                foreach (float x in new[] { 14f, w - 18f })
                {
                    g.FillEllipse(b, x, h * 0.2f, 4, 4);
                    g.FillEllipse(b, x, h * 0.8f - 4, 4, 4);
                }
        }));
        plate("Results_s_UI_L", 399, 97, Rgb(55, 58, 62), Rgb(25, 27, 30), 0, 0);
        plate("Results_s_UI", 449, 117, Rgb(55, 58, 62), Rgb(25, 27, 30), 0, 0);
        plate("Results_s_UI_R", 399, 97, Rgb(150, 135, 125, 235), Rgb(105, 92, 85, 235), 0, 0);
        plate("Results_s_UI_R2", 432, 117, Rgb(150, 135, 125, 235), Rgb(105, 92, 85, 235), 0, 0);
        res.Add(S("Results_s_UI_Rs", 60, 97, (g, w, h) =>
        {
            using (var pen = new Pen(Rgb(225, 225, 230), 4)) g.DrawLines(pen, new[] { new PointF(14, h * 0.12f), new PointF(w - 20, h * 0.12f), new PointF(w - 20, h * 0.88f), new PointF(14, h * 0.88f) });
        }));
        res.Add(S("Results_UI_Blue", 441, 86, (g, w, h) => Gauge(g, new RectangleF(2, h * 0.12f, w - 4, h * 0.76f), 0, 0, Rgb(110, 210, 255), Rgb(35, 150, 225), Rgb(15, 95, 180))));
        Action<string, string, Color, Color> small = (name, s, top, bottom) => res.Add(S("Results_Rank_" + name, 149, 110, (g, w, h) => Text(g, s, new RectangleF(18, 10, w - 36, h - 20), top, bottom, Rgb(20, 20, 20, 220), 3, Latin, 1.25f, 0, 0.3f)));
        small("Ss", "S", Rgb(255, 245, 160), Rgb(235, 150, 20));
        small("As", "A", Rgb(255, 170, 140), Rgb(230, 40, 30));
        small("Bs", "B", Rgb(160, 215, 255), Rgb(30, 110, 230));
        small("Cs", "C", Rgb(190, 255, 170), Rgb(40, 190, 50));
        c["sharedassets130.assets:138"] = res;

        // sharedassets131:146..147: the credits line (UICredit) and the coin page's numbers
        var credits = new List<HudSprite>();
        credits.AddRange(Digits("", 46, 40, Color.White, Rgb(205, 215, 230), Rgb(15, 25, 45, 220), 2, 1.05f));
        // INSERT <n> COIN(S): the number (its own widgets) stands in the gap
        credits.Add(S("Credits_Text_CoinStart", 247, 41, (g, w, h) =>
        {
            Text(g, "INSERT", new RectangleF(2, 9, 96, h - 18), Color.White, Rgb(205, 215, 230), Rgb(15, 25, 45, 220), 1.8f, Latin, 1.1f, -1);
            Text(g, "COIN(S)", new RectangleF(158, 9, w - 160, h - 18), Color.White, Rgb(205, 215, 230), Rgb(15, 25, 45, 220), 1.8f, Latin, 1.1f, 1);
        }));
        credits.Add(S("Credits_Text_CoinContinue", 248, 41, (g, w, h) =>
        {
            Text(g, "INSERT", new RectangleF(2, 9, 96, h - 18), Color.White, Rgb(205, 215, 230), Rgb(15, 25, 45, 220), 1.8f, Latin, 1.1f, -1);
            Text(g, "COIN(S)", new RectangleF(160, 9, w - 162, h - 18), Color.White, Rgb(205, 215, 230), Rgb(15, 25, 45, 220), 1.8f, Latin, 1.1f, 1);
        }));
        Action<string, int, int, string> press = (name, w0, h0, then) => credits.Add(S(name, w0, h0, (g, w, h) =>
        {
            // both rows above the credits line, which crosses the widget 16 px over its bottom
            float rows = h - 20;
            Text(g, "PRESS", new RectangleF(w * 0.18f, 1, w * 0.46f, rows * 0.47f), Color.White, Rgb(205, 215, 230), Rgb(15, 25, 45, 220), 1.4f, Latin, 1.1f, 1);
            StartButton(g, new RectangleF(w * 0.66f, 0, rows * 0.5f, rows * 0.5f));
            Text(g, then, new RectangleF(w * 0.1f, rows * 0.53f, w * 0.8f, rows * 0.45f), Color.White, Rgb(205, 215, 230), Rgb(15, 25, 45, 220), 1.4f, Latin, 1.1f);
        }));
        press("Credits_Text_ButtonStart", 159, 57, "TO START");
        press("Credits_Text_ButtonContinue", 161, 61, "TO CONTINUE");
        // above the credits line (16 px over the widgets' bottom), as the cabinet draws them
        Func<string, int, int, string, HudSprite> above = (name, w0, h0, text) => S(name, w0, h0, (g, W, H) =>
            Text(g, text, new RectangleF(3, 1, W - 6, H - 21), Color.White, Rgb(205, 215, 230), Rgb(15, 25, 45, 220), Math.Max(1.5f, H / 22f), Latin, 1.1f));
        credits.Add(above("Credits_Text_PlzWait", 129, 41, "PLEASE WAIT"));
        credits.Add(Words("Credits_Text_Coins", 104, 41, "CREDIT", 0.25f));
        credits.Add(above("Credits_Text_FreePlay", 136, 41, "FREE PLAY"));
        c["sharedassets131.assets:146"] = credits;
        var creditBands = new List<HudSprite>();
        creditBands.Add(S("Credits_Text_Bottom", 286, 37, (g, w, h) => Band(g, w, h, Rgb(0, 0, 0, 150), 0.22f)));
        Action<string, int, int> line = (name, w0, h0) => creditBands.Add(S(name, w0, h0, (g, w, h) =>
        {
            using (var br = new LinearGradientBrush(new RectangleF(-1, 0, w + 2, h), blue, blue, LinearGradientMode.Horizontal))
            {
                br.InterpolationColors = new ColorBlend { Colors = new[] { Color.FromArgb(0, blue), paleBlue, Color.White, paleBlue, Color.FromArgb(0, blue) }, Positions = new[] { 0f, 0.25f, 0.5f, 0.75f, 1f } };
                g.FillRectangle(br, 0, h / 2f - 1.5f, w, 3);
            }
        }));
        line("credits_deco", 289, 16);
        line("credits_deco2", 481, 19);
        c["sharedassets131.assets:147"] = creditBands;
        TutorialSprites(c);
        HurtSprites(c);
        return c;
    }

    // ---- pieces of the game's own movies ----

    /// The game's data folder's parent (the movies are in data/movies): set by Atlases().
    static string movieHome;
    static readonly Dictionary<string, byte[]> movieFrames = new Dictionary<string, byte[]>();

    /// A 1920x1080 frame of one of the game's movies (RGB, rows top first), null without the movie
    /// or ffmpeg. `slow`: decoded from the movie's start (op.avi's index is wrong past 18 s, a
    /// seek there lands elsewhere).
    static byte[] MovieFrame(string movie, double time, bool slow)
    {
        string key = movie + "@" + time.ToString("0.000", Inv);
        byte[] frame;
        if (movieFrames.TryGetValue(key, out frame))
            return frame;
        string path = Path.Combine(movieHome, "data", "movies", movie);
        try
        {
            string seek = "-ss " + time.ToString("0.000", Inv), input = "-i \"" + path + "\"";
            var psi = new System.Diagnostics.ProcessStartInfo("ffmpeg", "-v quiet " + (slow ? input + " " + seek : seek + " " + input) + " -frames:v 1 -vf scale=1920:1080 -f rawvideo -pix_fmt rgb24 -")
                { RedirectStandardOutput = true, UseShellExecute = false };
            using (var p = System.Diagnostics.Process.Start(psi))
            using (var ms = new MemoryStream())
            {
                p.StandardOutput.BaseStream.CopyTo(ms);
                p.WaitForExit();
                frame = ms.Length == 1920 * 1080 * 3 ? ms.ToArray() : null;
            }
        }
        catch (System.ComponentModel.Win32Exception) { frame = null; }
        if (frame == null)
            Console.Error.WriteLine("warning: no picture from {0} at {1} s (ffmpeg missing?)", path, time);
        movieFrames[key] = frame;
        return frame;
    }

    /// A frame's colour at a point (bilinear), 0..255.
    static void MovieColour(byte[] f, double x, double y, double[] rgb)
    {
        x = Math.Max(0, Math.Min(1918.999, x - 0.5)); y = Math.Max(0, Math.Min(1078.999, y - 0.5));
        int ix = (int)x, iy = (int)y;
        double a = x - ix, b = y - iy;
        int o = (iy * 1920 + ix) * 3;
        for (int k = 0; k < 3; k++)
            rgb[k] = (f[o + k] * (1 - a) + f[o + 3 + k] * a) * (1 - b) + (f[o + 5760 + k] * (1 - a) + f[o + 5763 + k] * a) * b;
    }

    /// A sprite cut from a movie: the frame's rectangle (x, y, w, h), its point (u, v) in 0..1
    /// turned `angle` degrees counterclockwise about the rectangle's bottom centre, drawn w0 x h0.
    /// `alpha`: the pixel's opacity from its colour (0..255) and place; the colour is then freed
    /// from the black behind it.
    static HudSprite Cut(string name, int w0, int h0, string movie, double time, double[] r, Func<double[], double, double, double> alpha, double angle = 0, bool slow = false)
    {
        var px = new byte[w0 * h0 * 4];
        byte[] f = MovieFrame(movie, time, slow);
        double c = Math.Cos(angle * Math.PI / 180), s = Math.Sin(angle * Math.PI / 180);
        var rgb = new double[3];
        for (int y = 0; f != null && y < h0; y++)
            for (int x = 0; x < w0; x++)
            {
                double u = (x + 0.5) / w0, v = (y + 0.5) / h0, right = (u - 0.5) * r[2], up = (1 - v) * r[3];
                MovieColour(f, r[0] + r[2] / 2 + right * c - up * s, r[1] + r[3] - right * s - up * c, rgb);
                double a = Math.Max(0, Math.Min(1, alpha(rgb, u, v)));
                int o = (y * w0 + x) * 4;
                for (int k = 0; k < 3; k++)
                    px[o + k] = (byte)Math.Round(Math.Min(255, a > 0.004 ? rgb[k] / a : 0));
                px[o + 3] = (byte)Math.Round(255 * a);
            }
        return new HudSprite { Name = name, W = w0, H = h0, Rgba = px };
    }

    static double Brightest(double[] c) { return Math.Max(c[0], Math.Max(c[1], c[2])); }

    /// Light drawn on black (outlines, glows): as opaque as it is bright.
    static double Light(double[] c, double u, double v) { return (Brightest(c) - 10) / 235; }

    /// Things drawn on black: opaque but for the black.
    static double Matte(double[] c, double u, double v) { return (Brightest(c) - 12) / 40; }

    /// Outlines traced from the cabinet's video (`x,y x,y ... | x,y ...`), glowing yellow, fading
    /// out at the sprite's foot as the readable poses do.
    static HudSprite Outline(string name, int w0, int h0, string paths, float width = 2.2f)
    {
        return S(name, w0, h0, (g, w, h) =>
        {
            foreach (string path in paths.Split('|'))
            {
                var pts = path.Trim().Split(' ').Select(p => p.Split(',')).Select(p => new PointF(float.Parse(p[0], Inv), float.Parse(p[1], Inv))).ToArray();
                foreach (var line in new[] { new { W = width + 5, C = Rgb(150, 150, 20, 40) }, new { W = width + 2, C = Rgb(200, 195, 40, 90) }, new { W = width, C = Rgb(250, 240, 110) } })
                    using (var br = new LinearGradientBrush(new RectangleF(0, h * 0.72f, w, h * 0.29f), line.C, Color.FromArgb(0, line.C), LinearGradientMode.Vertical) { WrapMode = WrapMode.TileFlipXY })
                    using (var solid = new SolidBrush(line.C))
                        for (int part = 0; part < 2; part++)
                        {
                            g.SetClip(part == 0 ? new RectangleF(0, 0, w, h * 0.73f) : new RectangleF(0, h * 0.73f, w, h * 0.27f));
                            using (var pen = new Pen(part == 0 ? (Brush)solid : br, line.W) { LineJoin = LineJoin.Round, StartCap = LineCap.Round, EndCap = LineCap.Round })
                                g.DrawLines(pen, pts);
                            g.ResetClip();
                        }
            }
        });
    }

    /// An arrow: its body tapering from the tail to the head, yellow turning orange at the tail.
    static void Arrow(Graphics g, PointF[] shape, RectangleF fade, float angle, Color tail)
    {
        var p = new GraphicsPath();
        p.AddPolygon(shape);
        using (var br = new LinearGradientBrush(fade, Rgb(255, 235, 60), tail, angle))
            g.FillPath(br, p);
        Stroke(g, p, Rgb(255, 245, 150), 1.5f);
    }

    /// A line of the panel's green lettering; `{S}` is the start button.
    static HudSprite Green(string name, int w0, int h0, string text)
    {
        return S(name, w0, h0, (g, w, h) =>
        {
            int at = text.IndexOf("{S}", StringComparison.Ordinal);
            Color top = Rgb(90, 255, 90), bottom = Rgb(20, 205, 40), edge = Rgb(0, 45, 10, 230);
            float m = h * 0.19f;
            if (at < 0)
            {
                Text(g, text, new RectangleF(4, m, w - 8, h - 2 * m), top, bottom, edge, 2.5f, Latin, 1.1f);
                return;
            }
            string before = text.Substring(0, at).Trim(), after = text.Substring(at + 3).Trim();
            float room = w - 8 - h, first = room * before.Length / (before.Length + after.Length + 0f);
            Text(g, before, new RectangleF(4, m, first, h - 2 * m), top, bottom, edge, 2.5f, Latin, 1.1f, 1);
            StartButton(g, new RectangleF(4 + first + h * 0.14f, h * 0.14f, h * 0.72f, h * 0.72f));
            Text(g, after, new RectangleF(4 + first + h, m, room - first, h - 2 * m), top, bottom, edge, 2.5f, Latin, 1.1f, -1);
        });
    }

    static void Annulus(Graphics g, float cx, float cy, float outer, float inner, Color top, Color bottom)
    {
        var p = new GraphicsPath();
        p.AddEllipse(cx - outer, cy - outer, 2 * outer, 2 * outer);
        p.AddEllipse(cx - inner, cy - inner, 2 * inner, 2 * inner);
        Fill(g, p, top, bottom);
    }

    /// The "How to Play" panel's atlases, each with its own material (see Atlases()) and render
    /// queue: the black and the blue screen first, then the words and the picture
    /// frame, the pictures, the poses, buttons and gauges, the glows and arrows. The meters (sharedassets129's shared
    /// material, 2980) go under the black. The UI camera stands amid the widgets, their distance
    /// to it orders nothing.
    static readonly Dictionary<string, int> TutorialQueues = new Dictionary<string, int>
    {
        { "sharedassets130.assets:146", 2990 }, { "sharedassets130.assets:145", 2992 }, { "sharedassets130.assets:142", 2993 },
        { "sharedassets130.assets:141", 2994 }, { "sharedassets130.assets:143", 2994 },
        { "sharedassets129.assets:60", 3001 }, { "sharedassets129.assets:61", 3002 },
        { "sharedassets130.assets:144", 3003 }, { "sharedassets130.assets:127", 3004 },
    };

    /// The in-game "How to Play" panel (level129's UIInGameTutorial: dodge, mashing, swimming,
    /// energy blast, fighting, weapon boxes, weak points). Its widgets lie exactly where the
    /// game's own how_to_play.avi shows them: the pictures are cut from it (the poses, the gun and
    /// hands, the gauges, the panel); what it does not show (the button and fight pages) is drawn
    /// after the cabinet's video, the lettering in English as there.
    static void TutorialSprites(Dictionary<string, List<HudSprite>> c)
    {
        const string how = "how_to_play.avi", op = "op.avi";
        Func<double, double, double, double, double[]> R = (x, y, w, h) => new[] { x, y, w, h };
        Color white = Color.White, orange = Rgb(255, 150, 20);

        // ---- sharedassets129:58, 59: the mashing gauge, the seconds ----
        var hud = c["sharedassets129.assets:58"];
        hud.AddRange(Digits("QTE_time_", 67, 58, white, Rgb(215, 225, 255), Rgb(70, 100, 230, 200), 4, 1.2f));
        hud.Add(S("QTE_time_sign", 18, 17, (g, w, h) => { using (var b = new SolidBrush(Rgb(240, 245, 255))) g.FillRectangle(b, 0, 0, w, h); }));
        hud.Add(S("QTE_NewPress_Bar", 356, 356, (g, w, h) => Annulus(g, 178, 178, 176, 101, white, Rgb(225, 225, 225))));
        hud.Add(S("QTE_NewPress_Bar_Bottom", 381, 381, (g, w, h) =>
        {
            Annulus(g, 190.5f, 190.5f, 178, 101, Rgb(0, 0, 0, 200), Rgb(0, 0, 0, 200));
            Annulus(g, 190.5f, 190.5f, 181, 177, Rgb(130, 170, 255), Rgb(90, 130, 240));
        }));
        hud.Add(S("QTE_NewPress_Deco2", 190, 191, (g, w, h) => Glow(g, new RectangleF(0, 0, w, h), Rgb(90, 85, 190, 255), 0.8f)));
        hud.Add(S("QTE_NewPress_Deco3", 192, 192, (g, w, h) => Annulus(g, 96, 96, 95, 91, Rgb(150, 160, 235), Rgb(110, 110, 200))));
        hud.Add(S("QTE_NewPress_Radius", 394, 394, (g, w, h) =>
        {
            Annulus(g, 197, 197, 188, 103, Rgb(110, 255, 90, 190), Rgb(60, 220, 50, 190));
            Annulus(g, 197, 197, 191, 185, Rgb(190, 255, 120), Rgb(120, 240, 60));
            Annulus(g, 197, 197, 106, 101, Rgb(190, 255, 120), Rgb(120, 240, 60));
        }));
        hud.Add(S("Crosshair_critical_Deco3", 199, 199, (g, w, h) => Annulus(g, 99.5f, 99.5f, 98, 0.5f, white, white)));
        // the safe zone's ends: a white bar in a green bracket
        Action<Graphics, int, int> end = (g, w, h) =>
        {
            using (var b = new SolidBrush(Rgb(130, 240, 40))) { g.FillRectangle(b, 2, 2, w - 4, 14); g.FillRectangle(b, 2, h - 16, w - 4, 14); g.FillRectangle(b, w * 0.55f, 2, w * 0.4f, h - 4); }
            using (var b = new SolidBrush(white)) g.FillRectangle(b, w * 0.3f, 10, w * 0.32f, h - 20);
        };
        var cap = S("QTE_NewCo-op_Bar_Radius_Deco", 28, 102, end);
        hud.Add(cap);
        c["sharedassets129.assets:59"].Add(S("QTE_NEW_PMD_SwimArrow", 118, 71, (g, w, h) =>
            Arrow(g, new[] { new PointF(114, 66), new PointF(112, 40), new PointF(92, 18), new PointF(64, 10), new PointF(36, 18), new PointF(28, 4), new PointF(3, 44), new PointF(48, 48), new PointF(41, 34), new PointF(62, 27), new PointF(82, 33), new PointF(94, 48), new PointF(98, 67) }, new RectangleF(0, 0, w, h), 0, orange)));

        // ---- sharedassets129:60: the poses (cut), the motion gauge, the button and its hand ----
        var qte = new List<HudSprite> { cap };
        qte.Add(Cut("QTE_NEW_PMD_Dodge_1s", 454, 477, how, 34, R(733, 266, 454, 477), Light));
        // the crawl's six pictures, one stroke to each side (lost-objects' patches: the last two
        // widgets both named the fourth)
        for (int i = 0; i < 6; i++)
            qte.Add(Cut("QTE_NEW_PMD_Swim0" + (i + 1), 518, 287, how, 23.6 + i * 0.1, R(700, 450, 518, 287), Light));
        qte.Add(S("QTE_NewCo-op_Bar", 702, 47, (g, w, h) => { Fill(g, Bar(new RectangleF(0, 0, w, h), 0, 0), white, Rgb(225, 225, 225)); }));
        qte.Add(Plain("QTE_NewCo-op_Bar_Botoom", Rgb(150, 150, 160)));
        qte.Add(S("QTE_NewCo-op_Bar_Radius", 489, 63, (g, w, h) =>
        {
            var p = Bar(new RectangleF(1, 6, w - 2, h - 12), 0, 0);
            Fill(g, p, Rgb(170, 255, 140, 200), Rgb(110, 235, 90, 200));
            Stroke(g, p, Rgb(150, 245, 60), 4);
        }));
        qte.Add(S("QTE_NewCo-op_Botoom", 604, 84, (g, w, h) =>
        {
            foreach (var pts in new[] { new[] { 6f, 28, 34, 6, 110, 6, 126, 14, 478, 14, 494, 6, 570, 6, 598, 28, 562, 68, 42, 68 }, new[] { 16f, 34, 44, 16, 560, 16, 588, 34, 552, 78, 52, 78 } })
            {
                var p = new GraphicsPath();
                p.AddPolygon(Enumerable.Range(0, pts.Length / 2).Select(i => new PointF(pts[2 * i], pts[2 * i + 1])).ToArray());
                Fill(g, p, Rgb(20, 60, 80, 150), Rgb(10, 35, 55, 150));
                Stroke(g, p, Rgb(80, 175, 205, 210), 2);
            }
        }));
        qte.Add(S("QTE_NewCo-op_Time_Botoom", 604, 110, (g, w, h) =>
        {
            using (var pen = new Pen(Rgb(110, 205, 240), 2.5f))
                foreach (int side in new[] { 0, 1 })
                    g.DrawLines(pen, new[] { new PointF(24, 48), new PointF(54, 82), new PointF(150, 82), new PointF(176, 104), new PointF(204, 104) }.Select(p => side == 0 ? p : new PointF(w - p.X, p.Y)).ToArray());
        }));
        qte.Add(S("QTE_NewPress_Warning2", 502, 124, (g, w, h) =>
        {
            var p = Bar(new RectangleF(w * 0.11f, h * 0.24f, w * 0.78f, h * 0.52f), 0, 0);
            Fill(g, p, Rgb(255, 60, 60, 60), Rgb(255, 40, 40, 60));
            Stroke(g, p, Rgb(255, 60, 60, 90), 9);
            Stroke(g, p, Rgb(255, 130, 130), 2.5f);
        }));
        qte.Add(S("QTE_Tutorial_BatterRadius_Deco", 183, 33, (g, w, h) =>
        {
            using (var pen = new Pen(Rgb(255, 225, 220), 3)) g.DrawLines(pen, new[] { new PointF(3, 5), new PointF(142, 5), new PointF(176, 28) });
            g.FillEllipse(Brushes.White, 172, 24, 8, 8);
        }));
        qte.Add(S("QTE_Press_Button_Point_new", 59, 57, (g, w, h) => StartButton(g, new RectangleF(3, 2, w - 6, h - 5))));
        // the button on its grey foot, and pressed: lower, lit
        Action<Graphics, RectangleF, bool> button = (g, r, lit) =>
        {
            var foot = new GraphicsPath();
            foot.AddPolygon(new[] { new PointF(r.X + r.Width * 0.09f, r.Y + r.Height * 0.36f), new PointF(r.X + r.Width * 0.91f, r.Y + r.Height * 0.36f), new PointF(r.Right, r.Y + r.Height * 0.66f), new PointF(r.X, r.Y + r.Height * 0.66f) });
            foot.AddEllipse(r.X, r.Y + r.Height * 0.38f, r.Width, r.Height * 0.6f);
            foot.FillMode = FillMode.Winding;
            Fill(g, foot, Rgb(215, 220, 225), Rgb(85, 92, 105));
            float drop = lit ? r.Height * 0.05f : 0;
            var rim = new GraphicsPath();
            rim.AddEllipse(r.X + r.Width * 0.06f, r.Y + drop, r.Width * 0.88f, r.Height * 0.8f);
            Fill(g, rim, Rgb(225, 235, 245), Rgb(120, 130, 150));
            var top = new GraphicsPath();
            top.AddEllipse(r.X + r.Width * 0.11f, r.Y + r.Height * 0.03f + drop, r.Width * 0.78f, r.Height * 0.68f);
            Fill(g, top, lit ? Rgb(120, 230, 255) : Rgb(60, 130, 255), lit ? Rgb(20, 150, 255) : Rgb(10, 45, 190));
            Stroke(g, top, Rgb(180, 220, 255), 2.5f);
            Text(g, "S", new RectangleF(r.X + r.Width * 0.3f, r.Y + r.Height * 0.12f + drop, r.Width * 0.4f, r.Height * 0.48f), white, Rgb(235, 245, 255), Rgb(10, 40, 130), 2, Latin, 1.05f);
        };
        qte.Add(S("QTE_Press_Button01", 255, 246, (g, w, h) => button(g, new RectangleF(3, 3, w - 6, h - 6), false)));
        qte.Add(S("QTE_Press_Button02", 296, 273, (g, w, h) =>
        {
            Glow(g, new RectangleF(0, 0, w, h * 0.95f), Rgb(60, 190, 255, 220), 0.55f);
            button(g, new RectangleF(24, 28, w - 48, h - 34), true);
        }));
        qte.Add(Outline("QTE_Press_Hand01", 214, 269, "89,125 75,102 62,85 51,68 42,49 33,29 29,17 31,10 37,7 43,10 51,26 65,49 82,70 91,82 101,83 | 41,8 42,-7 51,-11 59,-9 69,10 84,33 98,52 116,73 | 61,-3 69,-8 77,-3 85,8 98,29 118,52 137,68 | 95,23 101,19 110,24 131,49 147,65 160,91 170,111 178,135 189,147 203,155 221,173 | 39,127 65,135 85,142 | 56,150 75,155 95,166 120,180 147,185 160,202 178,235"));
        qte.Add(Outline("QTE_Press_Hand02", 251, 237, "101,128 77,106 47,83 18,57 -2,41 -4,33 2,27 10,30 28,43 54,61 | 2,27 -0,15 6,5 15,4 23,9 41,21 64,34 90,52 105,67 | 20,8 27,2 36,2 47,10 74,26 96,36 113,44 | 59,19 64,17 77,22 106,36 131,49 149,67 168,87 183,110 201,119 227,139 | 96,128 70,129 51,136 43,146 44,157 54,159 77,154 103,153 126,158 151,161 162,172 181,199"));
        // the mashing gauge and the seconds here too (patches.tsv points the panel's widgets to them)
        qte.AddRange(hud.Where(h => h != cap && (h.Name.StartsWith("QTE_NewPress_") || h.Name.StartsWith("QTE_time_") || h.Name == "Crosshair_critical_Deco3")));
        qte.Add(c["sharedassets129.assets:59"].First(h => h.Name == "QTE_NEW_PMD_SwimArrow"));
        c["sharedassets129.assets:60"] = qte;

        // ---- sharedassets129:61: the fight's poses, traced from the cabinet's video ----
        const string guard = "98,250 100,232 100,221 94,200 91,171 90,170 55,169 42,166 36,162 32,156 30,146 36,134 46,122 73,112 95,95 102,95 110,98 115,106 128,105 141,102 142,100 143,95 136,78 134,68 132,59 132,52 133,48 137,42 139,32 144,21 154,10 160,8 176,8 191,14 198,21 204,36 203,52 206,57 206,64 202,74 197,80 190,94 182,102 180,108 183,111 215,119 226,124 229,129 233,132 234,150 236,154 242,158 240,165 | 216,250 216,228 216,222 218,221 218,213 219,222 222,222 228,230 232,232 238,232 244,230 253,224 263,216 268,196 270,175 272,163 271,151 268,142 260,133 250,128 238,126 234,130";
        const string fist = "204,244 204,216 208,190 219,184 229,183 238,179 247,178 256,175 264,171 268,167 272,158 274,144 276,132 274,117 269,98 261,92 239,92 234,96 233,104 234,106 232,114 238,120 236,124 224,124 217,122 210,122 190,114 174,110 172,108 173,103 177,99 182,89 191,64 193,44 192,34 187,22 178,13 171,10 157,6 153,6 140,10 128,22 125,28 124,46 121,56 121,62 124,72 130,78 132,86 134,98 132,106 126,110 102,118 93,120 82,131 78,133 74,131 70,128 56,130 46,152 34,168 30,182 27,194 27,202 32,217 33,220 38,224 48,225 64,219 78,203 82,202 84,192 82,202 85,216 86,246";
        const string block = "77,275 74,239 76,222 84,202 84,184 86,172 94,164 106,161 113,153 142,138 146,134 145,126 137,112 134,110 131,109 126,104 122,98 123,84 119,64 120,58 127,46 132,40 144,34 153,32 169,32 180,39 190,49 194,65 196,67 209,66 222,70 228,78 232,88 239,98 249,116 251,138 254,149 254,159 252,172 253,196 250,212 249,244 246,272 | 201,101 200,111 194,125 193,117 196,100 201,101";
        var fight = new List<HudSprite>();
        fight.Add(Outline("QTE_NEW_PMD_Fight01", 318, 278, fist));
        fight.Add(Outline("QTE_NEW_PMD_Fight02", 376, 301, block));
        fight.Add(Outline("QTE_NEW_PMD_Fight03", 318, 278, fist));
        fight.Add(Outline("QTE_NEW_PMD_Fight04", 320, 278, guard));
        fight.Add(Outline("QTE_NEW_PMD_Fight05", 376, 301, block));
        fight.Add(Outline("QTE_NEW_PMD_Fight06", 320, 278, guard));
        fight.Add(S("QTE_NEW_PMD_FightArrow", 73, 132, (g, w, h) =>
            Arrow(g, new[] { new PointF(36, 2), new PointF(68, 34), new PointF(53, 32), new PointF(68, 129), new PointF(4, 129), new PointF(20, 32), new PointF(5, 34) }, new RectangleF(0, 0, w, h), 90, orange)));
        c["sharedassets129.assets:61"] = fight;

        // ---- sharedassets130:127: the energy ready's flicker ----
        var ready = new List<HudSprite>();
        for (int k = 0; k < 4; k++)
        {
            int seed = k;
            ready.Add(S("EnergyReady_0" + k, 176, 46, (g, w, h) =>
            {
                Glow(g, new RectangleF(0, h * 0.2f, w, h * 0.6f), Rgb(70, 190, 255, 190), 0.3f);
                var rnd = new Random(77 + seed);
                using (var pen = new Pen(Rgb(200, 245, 255, 220), 1.6f))
                    for (int n = 0; n < 2; n++)
                        g.DrawLines(pen, Enumerable.Range(0, 12).Select(i => new PointF(20 + i * (w - 40) / 11f, h * (0.5f + (i % 11 == 0 ? 0 : 0.32f * ((float)rnd.NextDouble() * 2 - 1))))).ToArray());
            }));
        }
        c["sharedassets130.assets:127"] = ready;

        // ---- sharedassets130:136: the warning before a quick-time event (cabinet video 2 949.9 s) ----
        Func<string, HudSprite> triangle = name => S(name, 297, 246, (g, w, h) =>
        {
            Glow(g, new RectangleF(0, 0, w, h), Rgb(255, 30, 20, 110), 0.3f);
            Func<float, PointF[]> tri = d => new[] { new PointF(w / 2f, 16 + 1.9f * d), new PointF(w - 28 - 1.7f * d, h - 24 - d), new PointF(28 + 1.7f * d, h - 24 - d) };
            using (var pen = new Pen(Rgb(255, 210, 200), 16) { LineJoin = LineJoin.Round }) g.DrawPolygon(pen, tri(6));
            using (var pen = new Pen(Rgb(230, 30, 25), 11) { LineJoin = LineJoin.Round }) g.DrawPolygon(pen, tri(6));
            var inside = new GraphicsPath();
            inside.AddPolygon(tri(14));
            Fill(g, inside, Rgb(120, 10, 10, 235), Rgb(60, 0, 0, 235));
            var mark = new GraphicsPath();
            mark.AddPolygon(new[] { new PointF(w / 2f - 14, 82), new PointF(w / 2f + 14, 82), new PointF(w / 2f + 7, 160), new PointF(w / 2f - 7, 160) });
            mark.AddEllipse(w / 2f - 12, 169, 24, 24);
            Fill(g, mark, white, Rgb(255, 225, 215));
        });
        Func<string, string, HudSprite> kind = (name, text) => S(name, 292, 84, (g, w, h) => Text(g, text, new RectangleF(4, 20, w - 8, h - 40), Rgb(255, 120, 100), Rgb(235, 30, 25), Rgb(50, 0, 0, 230), 3));
        c["sharedassets130.assets:136"] = new List<HudSprite>
        {
            triangle("ExclamationPoint"), triangle("ExclamationPoint2"), kind("ExclamationPoint_Text_ButtonType", "Button Event"),
            kind("ExclamationPoint_Text_PMDType", "Motion Event"), kind("ExclamationPoint_Text_DodgeType", "Get Ready !"),
        };

        // ---- sharedassets130:142: the panel, the energy blast's pages (cut) ----
        var panel = new List<HudSprite>();
        // 146, a new atlas: the black and the blue screen, under the contents (patches.tsv)
        c["sharedassets130.assets:146"] = new List<HudSprite> { Plain("QTE_Tutorial_FrameBottom", Color.Black), PanelSprite() };
        // the black picture frame, its thin outline and soft shadow
        var frame = S("QTE_Tutorial_ImageBottom", 706, 602, (g, w, h) =>
        {
            var r = new RectangleF(28, 16, w - 60, h - 72);
            for (int k = 6; k > 0; k--)
                Stroke(g, Rounded(r, 58), Rgb(0, 0, 10, 26), k * 5);
            Fill(g, Rounded(r, 58), Color.Black, Color.Black);
            Stroke(g, Rounded(r, 58), Rgb(170, 175, 190), 1.6f);
        });
        panel.Add(frame);
        panel.Add(S("QTE_Press_Button_Point_new", 59, 57, (g, w, h) => StartButton(g, new RectangleF(3, 2, w - 6, h - 5))));
        var band = S("Results_QTERankBottom", 205, 46, (g, w, h) => Band(g, w, h, Rgb(0, 0, 0, 170)));
        panel.Add(band);
        Func<double[], bool> isBlue = p => p[2] > p[0] + 45;
        panel.Add(Cut("Energy_Tutorial_HP1P", 706, 60, how, 13.2, R(600, 541, 706, 60), (p, u, v) => v < 0.75 && isBlue(p) ? Matte(p, u, v) : 0));
        panel.Add(Cut("Energy_Tutorial_HPBottom", 730, 66, how, 13.2, R(587, 547, 730, 66), (p, u, v) => v < 0.62 || u < 0.09 || u > 0.93 ? Matte(p, u, v) : 0));
        panel.Add(Cut("Player_Energy_Frame", 621, 40, how, 13.2, R(650, 580, 621, 40), (p, u, v) => v > 0.12 ? Matte(p, u, v) : 0));
        panel.Add(Plain("Player_Energy_Bottom", Rgb(18, 20, 26)));
        panel.Add(S("Player_energy", 183, 22, (g, w, h) => Gauge(g, new RectangleF(1, 5, w - 2, h - 10), 0, 0, Rgb(255, 225, 120), Rgb(255, 180, 30), Rgb(225, 130, 10))));
        panel.Add(Cut("Energy_Tutorial_Gun", 272, 284, how, 15.9, R(824, 472, 272, 284), (p, u, v) => u > 0.09 && u < 0.91 && !(v > 0.5 && (u < 0.2 || u > 0.8) && Brightest(p) > 200) ? Matte(p, u, v) * Math.Min(1, 6 * (1 - v)) : 0));
        panel.Add(Cut("Energy_Tutorial_Hands2", 112, 145, how, 15.9, R(781, 614, 112, 145), (p, u, v) => u < 0.62 || Brightest(p) > 150 ? (Brightest(p) - 60) / 110 : 0));
        // the hand coming down on the button: its picture stands upright, turned 51 degrees there
        panel.Add(Cut("Energy_Tutorial_Hands", 145, 391, how, 17, R(1276.6 - 72.5, 568.7 - 391, 145, 391), (p, u, v) => isBlue(p) || 379 - 113 * u + 246 * v < 338 ? 0 : (Brightest(p) - 14) / 40, 51));
        panel.Add(Cut("Energy_Tutorial_1PCrosshair", 130, 130, how, 13.6, R(873, 327, 130, 130), Light));
        panel.Add(Cut("QTE_Press_Arrow", 154, 165, how, 15.2, R(886, 370, 154, 165), (p, u, v) => p[0] - p[2] > 40 ? Matte(p, u, v) : 0));
        panel.Add(S("EnergyBar_Hint_Glow", 123, 112, (g, w, h) => Glow(g, new RectangleF(0, 0, w, h), Rgb(255, 255, 255, 230), 0.35f)));
        panel.Add(S("Energy_Tutorial_Arrow", 100, 74, (g, w, h) =>
        {
            var p = new GraphicsPath();
            p.AddPolygon(new[] { new PointF(6, 22), new PointF(58, 22), new PointF(58, 6), new PointF(95, 37), new PointF(58, 68), new PointF(58, 52), new PointF(6, 52) });
            Fill(g, p, Rgb(255, 205, 40), Rgb(255, 160, 10));
            Stroke(g, p, white, 5);
        }));
        panel.Add(S("EnergyProps_Glow", 294, 294, (g, w, h) =>
        {
            Glow(g, new RectangleF(w * 0.16f, h * 0.16f, w * 0.68f, h * 0.68f), Rgb(255, 225, 20, 235), 0.3f);
            var rnd = new Random(5);
            for (int k = 0; k < 90; k++)
            {
                double a = k * Math.PI / 45, far = w * (0.27 + 0.13 * rnd.NextDouble());
                using (var pen = new Pen(Rgb(255, 235, 70, 40 + rnd.Next(60)), 1.2f))
                    g.DrawLine(pen, w / 2f + (float)(Math.Cos(a) * w * 0.16), h / 2f + (float)(Math.Sin(a) * w * 0.16), w / 2f + (float)(Math.Cos(a) * far), h / 2f + (float)(Math.Sin(a) * far));
            }
        }));
        panel.Add(S("EnergyProps", 209, 226, (g, w, h) =>
        {
            g.TranslateTransform(w / 2f, h / 2f);
            g.RotateTransform(-29);
            Action<RectangleF, Color, Color, Color> tube = (r, left, mid, right) =>
            {
                var p = Rounded(r, 11);
                using (var br = new LinearGradientBrush(r, left, right, LinearGradientMode.Horizontal))
                {
                    br.InterpolationColors = new ColorBlend { Colors = new[] { left, mid, left, right }, Positions = new[] { 0f, 0.3f, 0.65f, 1f } };
                    g.FillPath(br, p);
                }
                Stroke(g, p, Rgb(40, 20, 10), 3);
            };
            tube(new RectangleF(-22, -103, 44, 20), Rgb(170, 170, 175), white, Rgb(110, 110, 115));
            tube(new RectangleF(-46, -90, 92, 34), Rgb(190, 190, 195), white, Rgb(120, 120, 125));
            tube(new RectangleF(-46, 62, 92, 34), Rgb(190, 190, 195), white, Rgb(120, 120, 125));
            tube(new RectangleF(-43, -62, 86, 130), Rgb(240, 130, 20), Rgb(255, 180, 60), Rgb(190, 85, 10));
            var bolt = new GraphicsPath();
            bolt.AddPolygon(new[] { new PointF(14, -46), new PointF(-22, 6), new PointF(-3, 6), new PointF(-14, 52), new PointF(24, -8), new PointF(5, -8) });
            Fill(g, bolt, Rgb(255, 250, 60), Rgb(255, 225, 20));
            Stroke(g, bolt, Rgb(90, 50, 0), 2.5f);
            g.ResetTransform();
        }));
        c["sharedassets130.assets:142"] = panel;

        // ---- sharedassets130:141, 143: the weapon boxes (not on any video), the weak points ----
        c["sharedassets130.assets:141"] = new List<HudSprite>
        {
            S("ForePlay_Glow02", 270, 290, (g, w, h) => Glow(g, new RectangleF(0, 0, w, h), Rgb(255, 215, 90, 150), 0.1f)),
            S("ForePlay_Image", 395, 440, (g, w, h) =>
            {
                // the stages' hidden weapon box: a riveted steel case, its latches and handle
                var box = new RectangleF(30, 130, w - 60, 200);
                var handle = Rounded(new RectangleF(w / 2f - 60, 96, 120, 60), 20);
                Stroke(g, handle, Rgb(60, 65, 75), 16);
                Stroke(g, handle, Rgb(150, 158, 170), 9);
                Fill(g, Rounded(box, 18), Rgb(150, 160, 175), Rgb(55, 62, 74));
                Stroke(g, Rounded(box, 18), Rgb(25, 28, 34), 5);
                Stroke(g, Rounded(new RectangleF(44, 144, w - 88, 172), 12), Rgb(205, 212, 222, 150), 2);
                using (var b = new SolidBrush(Rgb(30, 34, 42))) g.FillRectangle(b, 32, 212, w - 64, 7);
                foreach (float x in new[] { 90f, w - 130f })
                    Gauge(g, new RectangleF(x, 198, 40, 38), 0, 0, Rgb(255, 225, 120), Rgb(225, 165, 40), Rgb(150, 95, 15));
                Text(g, "WEAPON", new RectangleF(110, 244, w - 220, 44), Rgb(255, 235, 150), Rgb(235, 170, 40), Rgb(30, 25, 10), 2);
            }),
        };
        var weak = new List<HudSprite>();
        weak.AddRange(Digits("Tutorial_ForePlay_", 138, 126, Rgb(255, 250, 190), Rgb(240, 165, 30), Rgb(70, 35, 0), 4, 1.1f).Take(6));
        weak.Add(S("Tutorial_ForePlay_symbol", 92, 127, (g, w, h) => Text(g, "/", new RectangleF(8, 8, w - 16, h - 16), Rgb(255, 250, 190), Rgb(240, 165, 30), Rgb(70, 35, 0), 4)));
        // the gun on the panel's blue: its outline by hand, inside it the movie's picture
        var gun = new GraphicsPath();
        gun.AddPolygon("207,1 268,1 296,20 318,46 324,74 312,112 296,150 290,196 294,250 291,300 282,352 270,379 246,384 232,366 226,330 224,300 180,286 134,262 124,246 86,250 78,286 58,304 28,306 9,290 7,250 12,190 22,140 38,92 56,70 76,72 80,90 70,128 62,180 62,236 84,232 104,232 122,214 100,198 96,168 118,140 132,104 160,60 180,24".Split(' ').Select(p => p.Split(',')).Select(p => new PointF(int.Parse(p[0]), int.Parse(p[1]))).ToArray());
        weak.Add(Cut("Tutorial_Weakness_Image2", 355, 385, how, 1.7, R(386, 532, 355, 385), (p, u, v) => gun.IsVisible((float)(u * 355), (float)(v * 385)) ? 1 : 0));
        // the shots: a short blue beam from the muzzle, further on each picture
        for (int k = 1; k <= 3; k++)
        {
            int n = k;
            weak.Add(S("Tutorial_Weakness_Image3-" + k, 206, 214, (g, w, h) =>
            {
                float from = 0.05f + 0.28f * (n - 1), to = from + 0.3f;
                Func<float, PointF> at = t => new PointF(w * (0.28f + 0.6f * t), h * (0.86f - 0.8f * t));
                foreach (var l in new[] { new { W = 11f, C = Rgb(40, 120, 255, 110) }, new { W = 5f, C = Rgb(110, 200, 255) }, new { W = 2f, C = white } })
                    using (var pen = new Pen(l.C, l.W) { StartCap = LineCap.Round, EndCap = LineCap.Triangle })
                        g.DrawLine(pen, at(from), at(to));
            }));
        }
        // each stage's boss with its ring: Stage 1-2's from the how-to-play movie, the others'
        // from the attract movie, feathered as that one is
        Func<double[], double, double, double> feather = (p, u, v) => Math.Min(1, Math.Min(Math.Min(u, 1 - u) * 28, Math.Min(v, 1 - v) * 16));
        Action<string, string, double, double[], float, float> boss = (name, movie, time, r, cx, cy) =>
        {
            const int w0 = 688, h0 = 372;
            var cut = Cut(name, w0, h0, movie, time, r, feather, 0, movie == op);
            for (int i = 0; i < cut.Rgba.Length; i += 4)
                for (int k = 0; k < 3; k++)
                {
                    // the feather is no black: undo Cut()'s correction; the widget darkens by 0.86
                    double v = cut.Rgba[i + k] * (cut.Rgba[i + 3] / 255.0) * (movie == op ? 1.05 : 1.16);
                    cut.Rgba[i + k] = (byte)Math.Min(255, v);
                }
            if (cx > 0)
                Over(cut, g =>
                {
                    Glow(g, new RectangleF(cx - 40, cy - 40, 80, 80), Rgb(60, 210, 255, 210), 0.35f);
                    Annulus(g, cx, cy, 66, 50, Rgb(255, 215, 40), Rgb(215, 160, 0));
                    Annulus(g, cx, cy, 59, 56, Rgb(130, 95, 0), Rgb(110, 75, 0));
                    for (int k = 0; k < 3; k++)
                    {
                        double a = -Math.PI / 2 + k * 2 * Math.PI / 3;
                        Func<double, double, PointF> at = (d, off) => new PointF(cx + (float)(Math.Cos(a) * d - Math.Sin(a) * off), cy + (float)(Math.Sin(a) * d + Math.Cos(a) * off));
                        Arrow(g, new[] { at(44, 0), at(80, 18), at(74, 0), at(80, -18) }, new RectangleF(cx - 90, cy - 90, 180, 180), 90, Rgb(230, 170, 0));
                    }
                });
            weak.Add(cut);
        };
        boss("Tutorial_Weakness_ImageS_1-1", op, 23.1, R(280, 100, 1500, 811), 346, 119);
        boss("Tutorial_Weakness_ImageS_2-1", how, 2.5, R(498, 194, 918, 497), 0, 0);
        boss("Tutorial_Weakness_ImageS_3", op, 45.0, R(210, 100, 1500, 811), 482, 161);
        boss("Tutorial_Weakness_ImageS_4-1", op, 21.2, R(360, 110, 1480, 800), 495, 95);
        c["sharedassets130.assets:143"] = weak;

        // ---- sharedassets130:144: glows (tinted by their widgets) and the dodge's arrow ----
        c["sharedassets130.assets:144"] = new List<HudSprite>
        {
            S("EnergyBar_Use", 164, 28, (g, w, h) => Glow(g, new RectangleF(0, 0, w, h), white, 0.6f)),
            S("EnergyBar_UseGlow", 378, 48, (g, w, h) => Glow(g, new RectangleF(0, 0, w, h), Rgb(255, 255, 255, 220), 0.1f)),
            S("QTE_NEW_PMD_Arrow2", 356, 99, (g, w, h) => Arrow(g, new[] { new PointF(352, 88), new PointF(300, 46), new PointF(230, 22), new PointF(160, 18), new PointF(82, 32), new PointF(74, 8), new PointF(4, 66), new PointF(92, 92), new PointF(86, 66), new PointF(160, 48), new PointF(226, 50), new PointF(292, 68) }, new RectangleF(0, 0, w, h), 0, Rgb(255, 170, 20))),
            S("QTE_NewPress_Bar_success_Glow", 412, 412, (g, w, h) => { for (int k = 1; k <= 8; k++) Annulus(g, 206, 206, 176 + 3.5f * k, 101 - 2 * k, Rgb(255, 255, 255, 22), Rgb(255, 255, 255, 22)); }),
            S("WeakRingNEW_Bottom", 208, 208, (g, w, h) => Glow(g, new RectangleF(0, 0, w, h), white, 0.85f)),
        };

        // ---- sharedassets130:145: the words ----
        var words = new List<HudSprite> { frame };
        words.Add(S("QTE_Tutorial_Title", 640, 97, (g, w, h) => Text(g, "How to Play", new RectangleF(6, 14, w - 12, h - 28), Rgb(255, 250, 205), Rgb(225, 150, 35), Rgb(60, 30, 0, 230), 3, Latin, 1.2f)));
        words.Add(S("QTE_Tutorial_BatterRadius_Text", 133, 39, (g, w, h) => Text(g, "Safe !", new RectangleF(3, 5, w - 6, h - 10), white, Rgb(225, 230, 240), Rgb(20, 20, 30, 220), 2, Latin, 1.1f, -1)));
        words.Add(Green("QTE_Tutorial_Text", 797, 78, "Follow the instructions on the screen"));
        words.Add(Green("QTE_Tutorial_Text2", 773, 78, "Press {S} button to activate the energy blast!"));
        words.Add(Green("QTE_Tutorial_Text4", 1040, 81, "Aim at the weakness on the monster to do damage."));
        words.Add(Green("QTE_Tutorial_Text5", 874, 80, "Press {S} button rapidly to fill the gauge"));
        words.Add(Green("QTE_Tutorial_ForePlay_Text1", 592, 76, "The more weapon boxes found"));
        words.Add(Green("QTE_Tutorial_ForePlay_Text2", 559, 76, "in the other stages,"));
        words.Add(Green("QTE_Tutorial_ForePlay_Text3", 659, 78, "the easier the last monster"));
        Action<string, int, int, string> gold = (name, w0, h0, text) => words.Add(S(name, w0, h0, (g, w, h) => Text(g, text, new RectangleF(5, h * 0.2f, w - 10, h * 0.6f), Rgb(255, 250, 205), Rgb(225, 150, 35), Rgb(60, 30, 0, 230), 2.5f, Latin, 1.1f)));
        gold("Tutorial_ForePlay_Title1", 398, 76, "WEAPON BOXES");
        gold("Tutorial_ForePlay_Title2", 327, 71, "LAST MONSTER");
        Action<int, string, Color, Color> level = (n, text, top, bottom) => words.Add(S("Tutorial_ForePlay_Difficult_" + n, 133, 135, (g, w, h) => Text(g, text, new RectangleF(5, 40, w - 10, h - 80), top, bottom, Rgb(20, 20, 20), 3)));
        level(0, "HARD", Rgb(255, 150, 120), Rgb(225, 30, 20));
        level(1, "NORMAL", Rgb(255, 245, 150), Rgb(235, 165, 20));
        level(2, "EASY", Rgb(190, 255, 170), Rgb(40, 200, 60));
        words.Add(band);
        c["sharedassets130.assets:145"] = words;
    }

    static GraphicsPath Rounded(RectangleF r, float radius)
    {
        var p = new GraphicsPath();
        float d = 2 * radius;
        p.AddArc(r.X, r.Y, d, d, 180, 90);
        p.AddArc(r.Right - d, r.Y, d, d, 270, 90);
        p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
        p.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
        p.CloseFigure();
        return p;
    }

    /// Paints over a cut sprite.
    static void Over(HudSprite s, Action<Graphics> paint)
    {
        byte[] add = Paint(S(s.Name, s.W, s.H, (g, w, h) => paint(g)));
        for (int i = 0; i < add.Length; i += 4)
        {
            double a = add[i + 3] / 255.0, b = s.Rgba[i + 3] / 255.0, t = a + b * (1 - a);
            for (int k = 0; k < 3 && t > 0; k++)
                s.Rgba[i + k] = (byte)Math.Round((add[i + k] * a + s.Rgba[i + k] * b * (1 - a)) / t);
            s.Rgba[i + 3] = (byte)Math.Round(255 * t);
        }
    }

    /// The panel's blue screen (Tutorial_BG) at half its size: how_to_play.avi's, the picture
    /// frame, the title and the words in front of it bridged from both their sides.
    static HudSprite PanelSprite()
    {
        const int w = 916, h = 427;
        const double x0 = 44, y0 = 91, sx = 1833.0 / w, sy = 854.0 / h;
        var px = new byte[w * h * 4];
        byte[] f = MovieFrame("how_to_play.avi", 34, false);
        double[] a = new double[3], b = new double[3], p = new double[3];
        for (int y = 0; f != null && y < h; y++)
        {
            double my = y0 + (y + 0.5) * sy, left = 0, right = 0;
            if (my < 165) { left = 800; right = 1120; }
            else if (my > 195 && my < 742) { left = 596; right = 1322; }
            else if (my >= 742 && my < 838) { left = 545; right = 1378; }
            for (int x = 0; x < w; x++)
            {
                double mx = x0 + (x + 0.5) * sx;
                MovieColour(f, mx, my, p);
                if (mx > left && mx < right)
                {
                    double t = (mx - left) / (right - left);
                    // each side mirrored inwards keeps the screen's fine grid
                    MovieColour(f, Math.Max(x0, left - 120 + Math.Abs((mx - left) % 240 - 120)), my, a);
                    MovieColour(f, Math.Min(1870, right + 120 - Math.Abs((right - mx) % 240 - 120)), my, b);
                    t = t * t * (3 - 2 * t);
                    for (int k = 0; k < 3; k++) p[k] = a[k] * (1 - t) + b[k] * t;
                }
                // the sleeping stage behind it, faint under the panel's foot
                double alpha = Math.Max(0, Math.Min(1, (Brightest(p) - 14) / 60)) * (p[2] >= p[1] ? 1 : 0);
                int o = (y * w + x) * 4;
                for (int k = 0; k < 3; k++) px[o + k] = (byte)Math.Round(p[k]);
                px[o + 3] = (byte)Math.Round(255 * alpha);
            }
        }
        return new HudSprite { Name = "Tutorial_BG", W = w, H = h, Rgba = px };
    }

    // ---- writing the atlases and fonts ----

    /// A sprite's picture, RGBA32 rows top first (System.Drawing's straight BGRA turned round).
    static byte[] Paint(HudSprite s)
    {
        using (var bmp = new Bitmap(s.W, s.H, PixelFormat.Format32bppArgb))
        {
            using (var g = Graphics.FromImage(bmp))
            {
                g.Clear(Color.Transparent);
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.TextRenderingHint = TextRenderingHint.AntiAlias;
                g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                s.Paint(g, s.W, s.H);
            }
            return Pixels(bmp);
        }
    }

    static byte[] Pixels(Bitmap bmp)
    {
        var data = bmp.LockBits(new Rectangle(0, 0, bmp.Width, bmp.Height), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        var px = new byte[bmp.Width * bmp.Height * 4];
        for (int y = 0; y < bmp.Height; y++)
            Marshal.Copy(data.Scan0 + y * data.Stride, px, y * bmp.Width * 4, bmp.Width * 4);
        bmp.UnlockBits(data);
        for (int i = 0; i < px.Length; i += 4)
        {
            byte b = px[i];
            px[i] = px[i + 2];
            px[i + 2] = b;
        }
        return px;
    }

    /// Shelf packing: each item's top left corner in a `width` wide picture, 2 pixels apart
    /// (no bleeding under bilinear filtering); the picture's height (a multiple of 4).
    static int Pack(List<int[]> sizes, int width, out List<int[]> at)
    {
        const int gap = 2;
        var order = Enumerable.Range(0, sizes.Count).OrderByDescending(i => sizes[i][1]).ThenByDescending(i => sizes[i][0]).ToList();
        at = new List<int[]>(new int[sizes.Count][]);
        int x = 0, y = 0, shelf = 0;
        foreach (int i in order)
        {
            int w = sizes[i][0], h = sizes[i][1];
            if (w + gap > width)
                throw new InvalidDataException("a sprite wider than its atlas");
            if (x + w + gap > width)
            {
                x = 0;
                y += shelf;
                shelf = 0;
            }
            at[i] = new[] { x + gap / 2, y + gap / 2 };
            x += w + gap;
            shelf = Math.Max(shelf, h + gap);
        }
        // a multiple of 4 (Unity takes non power of two sizes without mipmaps)
        return (y + shelf + 3) / 4 * 4;
    }

    static byte[] Texture(string name, int width, int height, byte[] pixels)
    {
        // Texture2D (4.6): name, width, height, image size, format (RGBA32), no mipmaps,
        // readable, read allowed, image count, dimension (2D), filter (bilinear), aniso, mip
        // bias, wrap (clamp), lightmap format, colour space, the image (bottom row first)
        var flipped = new byte[pixels.Length];
        for (int y = 0; y < height; y++)
            Buffer.BlockCopy(pixels, y * width * 4, flipped, (height - 1 - y) * width * 4, width * 4);
        return new Writer().Str(name).Int(width).Int(height).Int(flipped.Length).Int(4)
            .Bool(false).Bool(false).Bool(true).Align()
            .Int(1).Int(2).Int(1).Int(1).Int(0).Int(1).Int(0).Int(1)
            .Int(flipped.Length).Raw(flipped).Align().Bytes();
    }

    static int External(SerializedFile file, string name)
    {
        int i = file.Externals.FindIndex(e => e.Path == name);
        if (i < 0)
        {
            file.Externals.Add(new SerializedFile.External { Path = name });
            i = file.Externals.Count - 1;
        }
        return i + 1;
    }

    /// The prefab holding a lost atlas's or font's component: GameObject (components, layer,
    /// name, tag, active), Transform (no child, no father), the MonoBehaviour at `id`.
    static void Prefab(SerializedFile file, long id, string name, long go, byte[] behaviour)
    {
        const short MonoBehaviourClass = 114;
        long transform = go - 1;
        file.Objects.Add(new SerializedFile.Obj { PathId = go, TypeId = GameObjectClass, ClassId = GameObjectClass, Data = new Writer()
            .Int(2).Int(TransformClass).Int(0).Int((int)transform).Int(MonoBehaviourClass).Int(0).Int((int)id)
            .Int(0).Str(name).Raw(new byte[] { 0, 0, 1 }).Align().Bytes() });
        file.Objects.Add(new SerializedFile.Obj { PathId = transform, TypeId = TransformClass, ClassId = TransformClass, Data = new Writer()
            .Int(0).Int((int)go).Float(0).Float(0).Float(0).Float(1).Float(0).Float(0).Float(0).Float(1).Float(1).Float(1)
            .Int(0).Int(0).Int(0).Bytes() });
        file.Objects.Add(new SerializedFile.Obj { PathId = id, TypeId = -1, ClassId = MonoBehaviourClass, Data = behaviour });
    }

    /// A material of NGUI's Unlit/Transparent Colored stand-in (sharedassets0:100002) with
    /// `texture` as _MainTex: name, shader, keywords, render queue, the texture, no float or
    /// colour.
    static byte[] UiMaterial(string name, int shared0, long texture, int queue = -1)
    {
        const int transparentColored = 100002;
        return new Writer().Str(name).Int(shared0).Int(transparentColored).Int(0).Int(queue)
            .Int(1).Str("_MainTex").Int(0).Int((int)texture).Float(1).Float(1).Float(0).Float(0).Int(0).Int(0).Bytes();
    }

    /// lost-objects.tsv's atlas rows of one file: every atlas's sprites (HudCatalogue(), the weak
    /// point ring's from WeakRingAtlas()) packed into one texture. The in-game HUD's share one
    /// material; the "How to Play" panel's have one each, as the originals (TutorialQueues). Each atlas's
    /// first sprite, which widgets with no sprite name take, is transparent.
    static void Atlases(SerializedFile file, string folder, string fileName, List<string[]> rows, int script)
    {
        int shared0 = External(file, "sharedassets0.assets");
        long texture = int.MaxValue - 100, material = int.MaxValue - 101;
        movieHome = Path.GetDirectoryName(Path.GetFullPath(folder));
        var catalogue = HudCatalogue();
        // the pictures to pack: the transparent first sprite, then each atlas's
        var items = new List<HudSprite> { S("Lost", 4, 4, (g, w, h) => { }) };
        var weak = new Dictionary<string, int[]>();
        var names = new List<List<string>>();
        var lit = rows;
        rows = rows.Where(c => !HurtAtlases.Values.Any(ids => ids.Contains(fileName + ":" + c[1]))).ToList();
        foreach (string[] c in rows)
        {
            if (c[3] != "hud")
                throw new InvalidDataException("unknown atlas stand-in " + c[3]);
            var list = new List<string> { "Lost" };
            List<HudSprite> sprites;
            if (catalogue.TryGetValue(fileName + ":" + c[1], out sprites))
                foreach (var s in sprites)
                {
                    // (a sprite may stand in two of the file's atlases)
                    if (!items.Contains(s)) items.Add(s);
                    list.Add(s.Name);
                }
            if (fileName == "sharedassets129.assets" && (c[1] == "58" || c[1] == "59"))
            {
                if (weak.Count == 0)
                {
                    byte[] block = WeakRingAtlas(weak);
                    // its sprites lie in the top 640 rows (WeakRingAtlas() stores rows bottom first)
                    const int size = 1024, rowsUsed = 640;
                    var top = new byte[size * rowsUsed * 4];
                    for (int y = 0; y < rowsUsed; y++)
                        Buffer.BlockCopy(block, (size - 1 - y) * size * 4, top, y * size * 4, size * 4);
                    items.Add(new HudSprite { Name = "#weakring", W = size, H = rowsUsed, Rgba = top, Children = weak });
                }
                list.AddRange(c[1] == "58"
                    ? new[] { "WeakRingNEW_Bar1", "WeakRingNEW_Bar2", "WeakRingNEW_Bar3", "WeakRingNEW_TargetDeco", "WeakRingNEW_TargetDeco2" }
                    : new[] { "WeakRingNEW_Bottom", "WeakRingNEW_Bottom2" });
            }
            names.Add(list);
        }
        List<int[]> at;
        const int width = 2048;
        foreach (var hurt in HurtAtlases)
            HurtAtlas(file, fileName, lit, catalogue, hurt.Key, hurt.Value, shared0, script);
        int height = Pack(items.Select(s => new[] { s.W, s.H }).ToList(), width, out at);
        if (height > 4096)
            throw new InvalidDataException(fileName + ": the HUD sprites need more than a 2048x4096 texture");
        var pixels = new byte[width * height * 4];
        var rects = new Dictionary<string, int[]>();
        for (int i = 0; i < items.Count; i++)
        {
            var s = items[i];
            byte[] px = s.Rgba ?? Paint(s);
            for (int y = 0; y < s.H; y++)
                Buffer.BlockCopy(px, y * s.W * 4, pixels, ((at[i][1] + y) * width + at[i][0]) * 4, s.W * 4);
            if (s.Children != null)
            {
                foreach (var kv in s.Children)
                    rects[kv.Key] = new[] { at[i][0] + kv.Value[0], at[i][1] + kv.Value[1], kv.Value[2], kv.Value[3] };
            }
            else if (rects.ContainsKey(s.Name))
                throw new InvalidDataException(fileName + ": two HUD sprites named " + s.Name);
            else
                rects[s.Name] = new[] { at[i][0], at[i][1], s.W, s.H };
        }
        string label = Path.GetFileNameWithoutExtension(fileName);
        file.Objects.Add(new SerializedFile.Obj { PathId = texture, TypeId = TextureClass, ClassId = TextureClass, Data = Texture("HUD " + label, width, height, pixels) });
        file.Objects.Add(new SerializedFile.Obj { PathId = material, TypeId = MaterialClass, ClassId = MaterialClass, Data = UiMaterial("HUD " + label, shared0, texture, fileName == "sharedassets129.assets" ? 2980 : -1) });
        for (int k = 0; k < rows.Count; k++)
        {
            string[] c = rows[k];
            long id = long.Parse(c[1]), own = material;
            int queue;
            if (TutorialQueues.TryGetValue(fileName + ":" + c[1], out queue))
            {
                own = int.MaxValue - 1000 - k;
                file.Objects.Add(new SerializedFile.Obj { PathId = own, TypeId = MaterialClass, ClassId = MaterialClass, Data = UiMaterial("HUD " + label + " " + c[1], shared0, texture, queue) });
            }
            Prefab(file, id, c[4], int.MaxValue - 102 - 2 * k, AtlasData(int.MaxValue - 102 - 2 * k, shared0, script, own, names[k], rects));
        }
    }

    /// UIAtlas: MonoBehaviour (game object, enabled, script, name), material, sprites (name, outer
    /// and inner rects in pixels from the top left, rotated, paddings), coordinates (pixels), pixel
    /// size, no replacement.
    static byte[] AtlasData(long go, int shared0, int script, long material, List<string> names, Dictionary<string, int[]> rects)
    {
        var w = new Writer().Int(0).Int((int)go).Bool(true).Align().Int(shared0).Int(script).Str("")
            .Int(0).Int((int)material).Int(names.Count);
        foreach (string name in names)
        {
            int[] r = rects[name];
            w.Str(name);
            for (int twice = 0; twice < 2; twice++)
                w.Float(r[0]).Float(r[1]).Float(r[2]).Float(r[3]);
            w.Bool(false).Align().Float(0).Float(0).Float(0).Float(0);
        }
        return w.Int(0).Float(1).Int(0).Int(0).Bytes();
    }

    /// The hurt pictures' atlases, on textures and materials of their own: the pictures, then their
    /// light, added to the screen (its shader is lost-objects.tsv's row 100010).
    static readonly Dictionary<int, string[]> HurtAtlases = new Dictionary<int, string[]>
    {
        { 0, new[] { "sharedassets130.assets:130", "sharedassets130.assets:131" } },
        { 2, new[] { "sharedassets130.assets:132", "sharedassets130.assets:133" } },
        { 1, new[] { "sharedassets130.assets:134" } },
    };

    /// An object written by Atlases() besides the atlases themselves.
    static bool AtlasObject(long id)
    {
        long n = int.MaxValue - id;
        return n >= 100 && n < 200 || n >= 300 && n < 400 || n >= 1000 && n < 1100;
    }

    static void HurtAtlas(SerializedFile file, string fileName, List<string[]> all, Dictionary<string, List<HudSprite>> catalogue, int group, string[] ids, int shared0, int script)
    {
        var rows = all.Where(c => ids.Contains(fileName + ":" + c[1])).ToList();
        if (rows.Count == 0) return;
        var items = new List<HudSprite> { S("Lost", 4, 4, (g, w, h) => { }) };
        foreach (var c in rows) items.AddRange(catalogue[fileName + ":" + c[1]]);
        List<int[]> at;
        const int width = 2048;
        int height = Pack(items.Select(s => new[] { s.W, s.H }).ToList(), width, out at);
        if (height > 4096)
            throw new InvalidDataException(fileName + ": the hurt sprites need more than a 2048x4096 texture");
        var pixels = new byte[width * height * 4];
        var rects = new Dictionary<string, int[]>();
        for (int i = 0; i < items.Count; i++)
        {
            var s = items[i];
            byte[] px = s.Rgba ?? Paint(s);
            for (int y = 0; y < s.H; y++)
                Buffer.BlockCopy(px, y * s.W * 4, pixels, ((at[i][1] + y) * width + at[i][0]) * 4, s.W * 4);
            rects.Add(s.Name, new[] { at[i][0], at[i][1], s.W, s.H });
        }
        long texture = int.MaxValue - 300 - 2 * group, material = texture - 1;
        file.Objects.Add(new SerializedFile.Obj { PathId = texture, TypeId = TextureClass, ClassId = TextureClass, Data = Texture("Hurt " + group, width, height, pixels) });
        file.Objects.Add(new SerializedFile.Obj { PathId = material, TypeId = MaterialClass, ClassId = MaterialClass, Data = group != 1
            ? UiMaterial("Hurt " + group, shared0, texture)
            : new Writer().Str("Hurt " + group).Int(0).Int(100010).Int(0).Int(3001).Int(1).Str("_MainTex").Int(0).Int((int)texture).Float(1).Float(1).Float(0).Float(0)
                .Int(0).Int(1).Str("_TintColor").Float(0.5f).Float(0.5f).Float(0.5f).Float(0.5f).Bytes() });
        foreach (var c in rows)
        {
            long go = int.MaxValue - 310 - 2 * file.Objects.Count(o => o.PathId > int.MaxValue - 400 && o.PathId <= int.MaxValue - 310 && o.ClassId == GameObjectClass);
            var names = new List<string> { "Lost" };
            names.AddRange(catalogue[fileName + ":" + c[1]].Select(s => s.Name));
            Prefab(file, long.Parse(c[1]), c[4], go, AtlasData(go, shared0, script, material, names, rects));
        }
    }

    // ---- fonts ----

    /// The characters readable labels print with a font (`<file>:<path id>`): every UILabel
    /// (UIWidget's fields, then its font and text) of the listed files, and printable ASCII.
    static string FontCharacters(string folder, string[] files, string fontFile, long fontId, int labelScript)
    {
        var chars = new SortedSet<char>();
        for (char ch = ' '; ch <= '~'; ch++)
            chars.Add(ch);
        foreach (string name in files)
        {
            var f = SerializedFile.Read(Path.Combine(folder, name));
            Func<int, string> target = fid => fid == 0 ? name : fid <= f.Externals.Count ? Path.GetFileName(f.Externals[fid - 1].Path) : "";
            foreach (var o in f.Objects.Where(o => o.ClassId == 114))
            {
                byte[] d = o.Data;
                if (d.Length < 24 || target(BitConverter.ToInt32(d, 12)) != "sharedassets0.assets" || BitConverter.ToInt32(d, 16) != labelScript)
                    continue;
                // name, then UIWidget: material, texture, colour, pivot, depth
                int at = 24 + (BitConverter.ToInt32(d, 20) + 3) / 4 * 4 + 8 + 8 + 16 + 4 + 4;
                if (target(BitConverter.ToInt32(d, at)) != fontFile || BitConverter.ToInt32(d, at + 4) != fontId)
                    continue;
                int n = BitConverter.ToInt32(d, at + 8);
                foreach (char ch in System.Text.Encoding.UTF8.GetString(d, at + 12, n))
                    if (ch >= ' ')
                        chars.Add(ch);
            }
        }
        return new string(chars.ToArray());
    }

    /// lost-objects.tsv's font rows: an NGUI bitmap font (UIFont: material, BMFont glyph table)
    /// with its own material and texture. Stand-in column: `<family>:<style>:<pixel
    /// size>:<files whose labels give the characters>`. The glyphs are white (the labels tint
    /// them), on a baseline at 0.8 of the line.
    static void Fonts(SerializedFile file, string folder, string fileName, List<string[]> rows, int fontScript, int labelScript)
    {
        int shared0 = External(file, "sharedassets0.assets");
        for (int k = 0; k < rows.Count; k++)
        {
            string[] c = rows[k], spec = c[3].Split(':');
            long id = long.Parse(c[1]);
            var style = spec[1] == "bold" ? FontStyle.Bold : FontStyle.Regular;
            var family = Family(spec[0], style);
            int size = int.Parse(spec[2]);
            string chars = FontCharacters(folder, spec[3].Split(','), fileName, id, labelScript);
            // an optional fifth field: the Latin glyphs' width (the cabinet's narrow HUD face; a
            // wide one wraps "PRESS (S) TO START" onto the credits line's rule)
            float narrow = spec.Length > 4 ? float.Parse(spec[4], System.Globalization.CultureInfo.InvariantCulture) : 1;
            float em = size, ascent = em * family.GetCellAscent(style) / family.GetEmHeight(style);
            int baseline = (int)Math.Round(size * 0.8);
            var fmt = new StringFormat(StringFormat.GenericTypographic) { FormatFlags = StringFormatFlags.MeasureTrailingSpaces };
            // each glyph: its outline, its box and its advance
            var glyphs = new List<Tuple<char, GraphicsPath, Rectangle, int>>();
            using (var probe = new Bitmap(4, 4))
            using (var pg = Graphics.FromImage(probe))
            using (var font = new Font(family, em, style, GraphicsUnit.Pixel))
                foreach (char ch in chars)
                {
                    var p = new GraphicsPath();
                    p.AddString(ch.ToString(), family, (int)style, em, new PointF(0, 0), fmt);
                    float sx = ch < 0x2E80 ? narrow : 1;
                    if (sx != 1)
                        using (var m = new Matrix(sx, 0, 0, 1, 0, 0))
                            p.Transform(m);
                    RectangleF b = p.PointCount > 0 ? p.GetBounds() : RectangleF.Empty;
                    var box = b.Width > 0 ? Rectangle.FromLTRB((int)Math.Floor(b.Left) - 1, (int)Math.Floor(b.Top) - 1, (int)Math.Ceiling(b.Right) + 1, (int)Math.Ceiling(b.Bottom) + 1) : Rectangle.Empty;
                    int advance = (int)Math.Round(pg.MeasureString(ch.ToString(), font, new PointF(0, 0), fmt).Width * sx);
                    if (ch == ' ')
                        advance = (int)Math.Round(em * 0.3 * sx);
                    glyphs.Add(Tuple.Create(ch, p, box, advance));
                }
            List<int[]> at;
            int width = 1024;
            while (glyphs.Sum(t => (t.Item3.Width + 2) * (t.Item3.Height + 2)) > width * width * 0.7)
                width *= 2;
            int height = Pack(glyphs.Select(t => new[] { Math.Max(1, t.Item3.Width), Math.Max(1, t.Item3.Height) }).ToList(), width, out at);
            byte[] pixels;
            using (var bmp = new Bitmap(width, height, PixelFormat.Format32bppArgb))
            {
                using (var g = Graphics.FromImage(bmp))
                {
                    g.Clear(Color.FromArgb(0, 255, 255, 255));
                    g.SmoothingMode = SmoothingMode.AntiAlias;
                    for (int i = 0; i < glyphs.Count; i++)
                    {
                        var t = glyphs[i];
                        if (t.Item3.Width <= 0)
                            continue;
                        var m = new Matrix();
                        m.Translate(at[i][0] - t.Item3.Left, at[i][1] - t.Item3.Top);
                        t.Item2.Transform(m);
                        g.FillPath(Brushes.White, t.Item2);
                    }
                }
                pixels = Pixels(bmp);
            }
            long texture = int.MaxValue - 200 - 4 * k, material = texture - 1, go = texture - 2;
            file.Objects.Add(new SerializedFile.Obj { PathId = texture, TypeId = TextureClass, ClassId = TextureClass, Data = Texture(c[4], width, height, pixels) });
            file.Objects.Add(new SerializedFile.Obj { PathId = material, TypeId = MaterialClass, ClassId = MaterialClass, Data = UiMaterial(c[4], shared0, texture) });
            // UIFont: MonoBehaviour (game object, enabled, script, name), material, UV rect,
            // BMFont (size, base, texture width and height, sprite name, glyphs: index, x, y,
            // width, height, offsets, advance, channel, kerning), spacing, no atlas, no
            // replacement, pixel size, no symbol, no dynamic font (its size, style, offset)
            var w = new Writer().Int(0).Int((int)go).Bool(true).Align().Int(shared0).Int(fontScript).Str("")
                .Int(0).Int((int)material).Float(0).Float(0).Float(1).Float(1)
                .Int(size).Int(baseline).Int(width).Int(height).Str("").Int(glyphs.Count);
            for (int i = 0; i < glyphs.Count; i++)
            {
                var t = glyphs[i];
                bool empty = t.Item3.Width <= 0;
                w.Int(t.Item1).Int(empty ? 0 : at[i][0]).Int(empty ? 0 : at[i][1]).Int(t.Item3.Width).Int(t.Item3.Height)
                    .Int(t.Item3.Left).Int((int)Math.Round(t.Item3.Top - ascent + baseline)).Int(t.Item4).Int(15).Int(0);
            }
            w.Int(0).Int(0).Int(0).Int(0).Int(0).Int(0).Float(1).Int(0).Int(0).Int(0).Int(16).Int(0).Float(0);
            Prefab(file, id, c[4], go, w.Bytes());
            Console.WriteLine("{0}: font {1} ({2} glyphs, {3}x{4})", fileName, c[4], glyphs.Count, width, height);
        }
    }
}
