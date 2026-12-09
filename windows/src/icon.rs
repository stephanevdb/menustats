//! The notification-area icon: CPU and memory as concentric rings, like the Rings style,
//! drawn in the taskbar's text colour (or red during an alert).

use tiny_skia::{LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform};
use windows_sys::Win32::Foundation::TRUE;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

pub fn rings(cpu: f32, memory: f32, color: [u8; 3], size: i32) -> HICON {
    let s = size.max(16) as u32;
    let Some(mut pm) = Pixmap::new(s, s) else { return std::ptr::null_mut() };
    let f = s as f32;
    let width = f * 0.13;
    let gap = f * 0.07;
    let center = f / 2.0;
    for (i, fraction) in [cpu, memory].into_iter().enumerate() {
        let radius = f / 2.0 - width / 2.0 - 0.5 - i as f32 * (width + gap);
        arc(&mut pm, center, radius, 1.0, width, color, 80, false);
        arc(&mut pm, center, radius, fraction.clamp(0.02, 1.0), width, color, 255, true);
    }
    to_hicon(&pm)
}

fn arc(pm: &mut Pixmap, center: f32, radius: f32, fraction: f32, width: f32, color: [u8; 3], alpha: u8, round: bool) {
    let steps = ((64.0 * fraction).ceil() as usize).max(2);
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let t = fraction * i as f32 / steps as f32;
        let angle = -std::f32::consts::FRAC_PI_2 + t * std::f32::consts::TAU;
        let (x, y) = (center + radius * angle.cos(), center + radius * angle.sin());
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    let Some(path) = pb.finish() else { return };
    let mut paint = Paint::default();
    paint.set_color_rgba8(color[0], color[1], color[2], alpha);
    paint.anti_alias = true;
    let stroke = Stroke { width, line_cap: if round { LineCap::Round } else { LineCap::Butt }, ..Default::default() };
    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn to_hicon(pm: &Pixmap) -> HICON {
    let s = pm.width() as usize;
    unsafe {
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = s as i32;
        info.bmiHeader.biHeight = -(s as i32); // top-down
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;

        let screen = GetDC(std::ptr::null_mut());
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let color_bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        ReleaseDC(std::ptr::null_mut(), screen);
        if color_bitmap.is_null() || bits.is_null() {
            return std::ptr::null_mut();
        }
        // Icons take straight (not premultiplied) alpha, in BGRA order.
        let out = std::slice::from_raw_parts_mut(bits as *mut u8, s * s * 4);
        for (i, px) in pm.pixels().iter().enumerate() {
            let c = px.demultiply();
            out[i * 4..i * 4 + 4].copy_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
        }

        let mask_row = s.div_ceil(16) * 2;
        let mask_bits = vec![0u8; mask_row * s];
        let mask = CreateBitmap(s as i32, s as i32, 1, 1, mask_bits.as_ptr() as *const _);

        let icon_info = ICONINFO { fIcon: TRUE, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color_bitmap };
        let icon = CreateIconIndirect(&icon_info);
        DeleteObject(mask);
        DeleteObject(color_bitmap);
        icon
    }
}
