use crate::app::Action;
use crate::platform::win::*;
pub const WIDTH: i32 = 706;
pub const HEIGHT: i32 = 534;
pub const INK: u32 = 0x162641;
pub const BLUE: u32 = 0x255cda;
pub const PALE: u32 = 0xe9f0ff;
pub const FAINT: u32 = 0x526681;
pub const BG: u32 = 0xf5f7fb;
pub const WHITE: u32 = 0xffffff;
pub const GREEN: u32 = 0x087459;
pub const RED: u32 = 0xb52839;
pub const BORDER: u32 = 0xdce3ec;
pub const SLOT: R = [175, 104, 681, 389];
pub const LIVE_FRAME: R = SLOT;

pub struct Canvas {
    pub hits: Vec<(R, Action)>,
    pub scale: f32,
    dc: H,
    bmp: H,
    old: H,
    w: i32,
    h: i32,
    hover: Option<Action>,
    dark: bool,
}
pub fn px(s: f32, r: R) -> R {
    r.map(|v| (v as f32 * s).round() as i32)
}
// Only chrome drawn by a canvas explicitly opted into dark mode is themed.
// Artwork, icons, captures and opaque black output are never color-inverted.
fn palette(rgb: u32, text: bool) -> u32 {
    let r = rgb >> 16;
    let g = (rgb >> 8) & 255;
    let b = rgb & 255;
    if text {
        return match rgb {
            INK | 0x192742 | 0x16243c => 0xeef3ff,
            FAINT | 0x5d6c85 => 0xaebad0,
            0x965500 => 0xffcb80,
            WHITE => WHITE,
            RED => 0xff97a3,
            GREEN => 0x59d4ac,
            BLUE => 0x93b7ff,
            _ if r > g + 42 && r > b + 32 => 0xff97a3,
            _ if g > r + 45 && g > b => 0x59d4ac,
            _ if b > r + 74 && b > g + 32 => 0x93b7ff,
            _ if r > 194 && g > 194 && b > 194 => rgb,
            _ if g < 80 => 0xeef3ff,
            _ => 0xaebad0,
        };
    }
    match rgb {
        0xfefefe => 0xfefefe, // fixed light mark, e.g. switch thumb
        WHITE => 0x20242e,
        BG | 0xf6f8fc => 0x191d26,
        PALE | 0xe4edff => 0x2c3343,
        BORDER | 0xe2e7f0 | 0xdce3ee => 0x373f50,
        INK => 0xeef3ff,
        FAINT => 0xaebad0,
        0xdff6ec => 0x153c37,
        0xffefd4 => 0x473528,
        0xd9e7ff | 0xc5d9ff => 0x364c74,
        _ if r > 226 && r > g + 8 && r > b + 8 => 0x502b39,
        _ if b > 222 && b > r + 18 && g > 195 => 0x334266,
        _ if r >= 234 && g >= 234 && b >= 234 => 0x2b3240,
        _ if r > 176 && g > 176 && b > 176 => 0x525f77,
        // White-on-blue primary actions and dark preview/video backgrounds.
        _ => rgb,
    }
}
impl Canvas {
    pub fn set_dark(&mut self, enabled: bool) {
        self.dark = enabled;
    }
    pub fn dark(&self) -> bool {
        self.dark
    }
    fn shade(&self, color: u32, text: bool) -> u32 {
        if self.dark {
            palette(color, text)
        } else {
            color
        }
    }
    pub fn start(h: H, out: H, hover: Option<Action>) -> Self {
        Self::start_width(h, out, hover, WIDTH)
    }
    pub fn hover(&self) -> Option<Action> {
        self.hover
    }
    pub fn start_width(h: H, out: H, hover: Option<Action>, width: i32) -> Self {
        let [_, _, w, h] = client(h);
        Self::for_bitmap(out, w, h, width, hover)
    }
    pub fn for_bitmap(out: H, w: i32, h: i32, width: i32, hover: Option<Action>) -> Self {
        unsafe {
            let dc = CreateCompatibleDC(out);
            let bmp = CreateCompatibleBitmap(out, w, h);
            let old = SelectObject(dc, bmp);
            SetBkMode(dc, 1);
            let mut s = Self {
                dc,
                bmp,
                old,
                w,
                h,
                hover,
                hits: vec![],
                dark: false,
                scale: w as f32 / width as f32,
            };
            s.round(
                [0, 0, width + 1, (h as f32 / s.scale).ceil() as i32 + 2],
                BG,
                0,
            );
            s
        }
    }
    pub fn round(&mut self, r: R, c: u32, rad: i32) {
        let [l, t, r, b] = px(self.scale, r);
        let dia = (rad as f32 * 2. * self.scale) as i32;
        unsafe {
            let brush = CreateSolidBrush(rgb(self.shade(c, false)));
            let bg = SelectObject(self.dc, brush);
            let line = SelectObject(self.dc, GetStockObject(8));
            RoundRect(self.dc, l, t, r, b, dia, dia);
            SelectObject(self.dc, line);
            SelectObject(self.dc, bg);
            DeleteObject(brush);
        }
    }
    /// Draw a short, clipped linear gradient in the existing back buffer.
    pub fn gradient(&mut self, rect: R, from: u32, to: u32, radius: i32) {
        #[repr(C)]
        struct Vertex {
            x: i32,
            y: i32,
            r: u16,
            g: u16,
            b: u16,
            a: u16,
        }
        #[link(name = "msimg32")]
        unsafe extern "system" {
            fn GradientFill(
                dc: H,
                vertices: *const Vertex,
                count: u32,
                mesh: *const u32,
                n: u32,
                mode: u32,
            ) -> i32;
        }
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> H;
            fn SelectClipRgn(dc: H, region: H) -> i32;
        }
        let [l, t, r, b] = px(self.scale, rect);
        let vertex = |x, y, color: u32| Vertex {
            x,
            y,
            r: ((color >> 16) as u16) << 8,
            g: ((color >> 8) as u16) << 8,
            b: (color as u16) << 8,
            a: 0xff00,
        };
        let corners = [
            vertex(l, t, self.shade(from, false)),
            vertex(r, b, self.shade(to, false)),
        ];
        let indices = [0u32, 1u32];
        let diameter = (radius as f32 * 2. * self.scale).round() as i32;
        // All handles used here belong to the private memory DC.
        unsafe {
            let clip = if diameter > 0 {
                CreateRoundRectRgn(l, t, r + 1, b + 1, diameter, diameter)
            } else {
                0
            };
            if clip != 0 {
                SelectClipRgn(self.dc, clip);
            }
            let ok = GradientFill(self.dc, corners.as_ptr(), 2, indices.as_ptr(), 1, 0) != 0;
            if clip != 0 {
                SelectClipRgn(self.dc, 0);
                DeleteObject(clip);
            }
            if !ok {
                self.round(rect, from, radius);
            }
        }
    }
    pub fn txt(&self, r: R, s: &str, size: i32, color: u32, bold: bool, center: bool) {
        self.text_face(r, s, size, color, (bold, center), "Microsoft YaHei UI");
    }
    pub fn app_icon(&self, hwnd: H, bounds: R) -> bool {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetClassLongPtrW(hwnd: H, index: i32) -> usize;
        }
        if hwnd == 0 {
            return false;
        }
        // Class icons are borrowed. Never block another app with WM_GETICON.
        [-34, -14]
            .iter()
            .any(|index| self.draw_icon(unsafe { GetClassLongPtrW(hwnd, *index) } as H, bounds))
    }
    pub fn draw_icon(&self, icon: H, bounds: R) -> bool {
        Self::draw_icon_at(self.dc, icon, px(self.scale, bounds))
    }
    pub fn draw_icon_at(dc: H, icon: H, [l, t, r, b]: R) -> bool {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn DrawIconEx(
                dc: H,
                x: i32,
                y: i32,
                icon: H,
                w: i32,
                h: i32,
                step: u32,
                brush: H,
                flags: u32,
            ) -> i32;
        }
        icon != 0
            && r > l
            && b > t
            && unsafe { DrawIconEx(dc, l, t, icon, r - l, b - t, 0, 0, 3) != 0 }
    }
    pub fn focus_ring(&mut self, rect: R, color: u32) {
        let [l, t, r, b] = rect.map(|x| (x as f32 / self.scale).round() as i32);
        for part in [
            [l, t, r, t + 2],
            [l, b - 2, r, b],
            [l, t, l + 2, b],
            [r - 2, t, r, b],
        ] {
            self.round(part, color, 1)
        }
    }
    pub fn glyph(&self, r: R, icon: &str, size: i32, color: u32) {
        self.text_face(r, icon, size, color, (false, true), "Segoe MDL2 Assets");
    }
    fn text_face(
        &self,
        r: R,
        s: &str,
        size: i32,
        color: u32,
        (bold, center): (bool, bool),
        font_face: &str,
    ) {
        unsafe {
            let font = CreateFontW(
                -(size as f32 * self.scale).round() as i32,
                0,
                0,
                0,
                if bold { 650 } else { 400 },
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                wide(font_face).as_ptr(),
            );
            let orig = SelectObject(self.dc, font);
            SetTextColor(self.dc, rgb(self.shade(color, true)));
            let mut a = px(self.scale, r);
            DrawTextW(
                self.dc,
                wide(s).as_ptr(),
                -1,
                &mut a,
                0x8000 | 0x800 | 0x20 | 4 | u32::from(center),
            );
            SelectObject(self.dc, orig);
            DeleteObject(font);
        }
    }
    pub fn label(&self, x: i32, y: i32, end: i32, s: &str, color: u32, bold: bool) {
        self.txt([x, y, end, y + 23], s, 13, color, bold, false)
    }
    pub fn add(&mut self, r: R, id: Action) {
        self.hits.push((px(self.scale, r), id));
    }
    pub fn button(&mut self, r: R, id: Action, label: &str, style: u8) {
        let [l, t, ri, b] = r;
        let hover = self.hover == Some(id);
        let (bg, fg, line) = match style {
            1 => (if hover { 0x0b48b5 } else { BLUE }, WHITE, BLUE),
            2 => (if hover { 0xd9e7ff } else { PALE }, BLUE, 0xc5d9ff),
            3 => (if hover { 0xffdddd } else { 0xffefef }, RED, 0xf2d8da),
            4 => (if hover { 0x263245 } else { 0x111e32 }, WHITE, INK),
            5 => (0xeff2f7, 0x718198, BORDER),
            6 => (if hover { 0xac2331 } else { 0xc53142 }, WHITE, 0xc53142),
            _ => (
                if hover { PALE } else { WHITE },
                if hover { BLUE } else { INK },
                if hover { BLUE } else { BORDER },
            ),
        };
        self.round(r, line, 7);
        self.round([l + 1, t + 1, ri - 1, b - 1], bg, 6);
        self.txt([l + 3, t, ri - 3, b], label, 13, fg, style != 0, true);
        if style != 5 {
            self.add(r, id)
        }
    }
    pub fn link(&mut self, r: R, id: Action, icon: &str, label: &str, active: bool) {
        let [x, y, bottom_x, bottom_y] = r;
        let over = self.hover == Some(id);
        let fg = if over || active { BLUE } else { FAINT };
        if over || active {
            self.round(r, PALE, 7);
        }
        let start = (x + bottom_x - 21 - label.chars().count() as i32 * 12) / 2;
        self.glyph([start, y, start + 17, bottom_y], icon, 13, fg);
        self.txt(
            [start + 21, y, bottom_x, bottom_y],
            label,
            12,
            fg,
            false,
            false,
        );
        self.add(r, id);
    }
    pub fn status(&mut self, x: i32, y: i32, title: &str, color: u32) {
        let fill = match color {
            GREEN => 0xdff6ec,
            BLUE => PALE,
            FAINT => 0xeff3f8,
            _ => 0xffefd4,
        };
        self.round([x, y, x + 76, y + 25], fill, 12);
        self.round([x + 10, y + 10, x + 16, y + 16], color, 3);
        self.txt([x + 22, y, x + 74, y + 25], title, 12, color, true, false);
    }
    pub fn finish(mut self, out: H) -> Vec<(R, Action)> {
        unsafe {
            BitBlt(out, 0, 0, self.w, self.h, self.dc, 0, 0, 0x00cc0020);
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
        std::mem::take(&mut self.hits)
    }
    /// Upload a top-down, tightly packed 0x00RRGGBB raster into this canvas.
    /// Pixels and corners are in physical coordinates, already DPI scaled.
    pub fn raster(&mut self, [x, y, r, b]: R, pixels: &[u32], radius: i32) -> bool {
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn SetDIBitsToDevice(
                dc: H,
                x: i32,
                y: i32,
                w: u32,
                h: u32,
                srcx: i32,
                srcy: i32,
                start: u32,
                lines: u32,
                data: *const u32,
                info: *const u32,
                usage: u32,
            ) -> i32;
            fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> H;
            fn SelectClipRgn(dc: H, region: H) -> i32;
        }
        let (w, h) = (r.saturating_sub(x), b.saturating_sub(y));
        if self.dc == 0
            || w <= 0
            || h <= 0
            || w.checked_mul(h).map(|len| len as usize) != Some(pixels.len())
        {
            return false;
        }
        let header = [40, w as u32, (-h) as u32, (32 << 16) | 1, 0, 0, 0, 0, 0, 0];
        // SAFETY: header is a 40-byte BITMAPINFOHEADER (BI_RGB, 32bpp,
        // one plane). The slice covers exactly h scanlines; neither pointer
        // is retained by GDI. As with gradient(), this private DC is unclipped.
        unsafe {
            let diameter = 2 * radius;
            let clip = if diameter > 0 {
                let region = CreateRoundRectRgn(x, y, r + 1, b + 1, diameter, diameter);
                if region == 0 {
                    return false;
                }
                if SelectClipRgn(self.dc, region) == 0 {
                    DeleteObject(region);
                    return false;
                }
                region
            } else {
                0
            };
            let lines = SetDIBitsToDevice(
                self.dc,
                x,
                y,
                w as u32,
                h as u32,
                0,
                0,
                0,
                h as u32,
                pixels.as_ptr(),
                header.as_ptr(),
                0,
            );
            if clip != 0 {
                SelectClipRgn(self.dc, 0);
                DeleteObject(clip);
            }
            lines > 0
        }
    }
}
#[cfg(test)]
mod theme_tests {
    use super::*;
    #[test]
    fn dark_surfaces_and_foregrounds_remain_distinct() {
        assert_eq!(palette(WHITE, false), 0x20242e);
        assert_eq!(palette(0xfefefe, false), 0xfefefe);
        assert_eq!(palette(INK, true), 0xeef3ff);
        assert_eq!(palette(0x000000, false), 0);
        assert_eq!(palette(WHITE, true), WHITE);
        assert_eq!(palette(BLUE, false), BLUE);
        assert_ne!(palette(BLUE, true), BLUE);
        assert_ne!(palette(BORDER, false), palette(WHITE, false));
        assert_ne!(palette(PALE, false), palette(BLUE, true));
    }

    #[test]
    fn raster_checks_dimensions_and_transfers_top_down_without_theming() {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetDC(hwnd: H) -> H;
            fn ReleaseDC(hwnd: H, dc: H) -> i32;
        }
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn GetPixel(dc: H, x: i32, y: i32) -> u32;
        }
        // GetDC supplies the desktop pixel format only. All drawing and pixel
        // reads are confined to the private, synthetic back buffer.
        let screen = unsafe { GetDC(0) };
        assert_ne!(screen, 0);
        let mut canvas = Canvas::for_bitmap(screen, 24, 24, 24, None);
        unsafe { ReleaseDC(0, screen) };
        let sink = unsafe { CreateCompatibleDC(0) };
        assert_ne!(sink, 0);
        canvas.set_dark(true);
        let r = [2, 2, 18, 18];
        let mut pixels = [0x00ff00; 256];
        pixels[..128].fill(WHITE);
        let rejected =
            !canvas.raster(r, &pixels[..255], 0) && !canvas.raster([10, 10, 0, 0], &[], 0);
        let ok = canvas.raster(r, &pixels, 4);
        let checks = unsafe { (GetPixel(canvas.dc, 9, 5), GetPixel(canvas.dc, 9, 15)) };
        let _ = canvas.finish(sink);
        unsafe { DeleteDC(sink) };
        assert!(rejected && ok);
        assert_eq!(checks, (rgb(WHITE), rgb(0x00ff00)));
    }
}
