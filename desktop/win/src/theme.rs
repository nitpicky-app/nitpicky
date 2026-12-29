//! The theme the app's windows take from what is behind them (the Theme setting's "Match the app"): the background colour around
//! the followed field, read off the screen at a few points, and the Windows app theme to fall back on. Pixels only: no text, no
//! other window's content beyond a few colours that are not stored or sent anywhere.

use crate::field::Rect;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetWindowThreadProcessId, WindowFromPoint, GA_ROOT};
use windows::core::w;

/// The same rule as the extension's `hasDarkBackground` (content.js): 0.299 R + 0.587 G + 0.114 B under 128 is dark.
pub fn is_dark((r, g, b): (u8, u8, u8)) -> bool {
    0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b) < 128.0
}

fn luma((r, g, b): (u8, u8, u8)) -> f32 {
    0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b)
}

/// Dark or light from colours sampled around a field: the median's luminance, so the few samples that landed on text (or a scrollbar) don't
/// decide. None without samples.
pub fn dark_from(samples: &[(u8, u8, u8)]) -> Option<bool> {
    let mut lumas: Vec<f32> = samples.iter().map(|&c| luma(c)).collect();
    lumas.sort_by(f32::total_cmp);
    let mid = lumas.len() / 2;
    let median = match lumas.len() {
        0 => return None,
        n if n % 2 == 1 => lumas[mid],
        _ => (lumas[mid - 1] + lumas[mid]) / 2.0,
    };
    Some(median < 128.0)
}

/// Where to look: a 4 x 3 grid inside the field's rect (10%, 37%, 63%, 90% across; 15%, 50%, 85% down), leaving out the points on a line of
/// text when at least four are left (the rest is padding and background).
pub fn points(field: Rect, lines: &[Rect]) -> Vec<(i32, i32)> {
    let at = |origin: i32, size: i32, f: f32| origin + (size as f32 * f) as i32;
    let all: Vec<(i32, i32)> = [0.15, 0.5, 0.85]
        .iter()
        .flat_map(|&fy| [0.1, 0.37, 0.63, 0.9].iter().map(move |&fx| (at(field.left, field.width, fx), at(field.top, field.height, fy))))
        .collect();
    let off_text: Vec<(i32, i32)> = all.iter().copied().filter(|&(x, y)| !lines.iter().any(|l| x >= l.left && x < l.left + l.width && y >= l.top && y < l.top + l.height)).collect();
    if off_text.len() >= 4 { off_text } else { all }
}

/// The colour of one screen pixel (physical coordinates), unless it is not on a screen or is one of this app's own windows (the pill sits
/// beside the field, and would read as the app's background).
fn pixel(x: i32, y: i32) -> Option<(u8, u8, u8)> {
    // SAFETY: plain GDI reads; the screen DC is released before returning.
    unsafe {
        let root = GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT);
        let mut pid = 0;
        if !root.is_invalid() && GetWindowThreadProcessId(root, Some(&mut pid)) != 0 && pid == GetCurrentProcessId() {
            return None;
        }
        let dc = GetDC(None);
        let c = GetPixel(dc, x, y).0;
        ReleaseDC(None, dc);
        (c != 0xFFFF_FFFF).then_some(((c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8))
    }
}

/// Whether the background around `field` is dark; None when no point could be read (the caller falls back on `system_dark`).
pub fn sample_dark(field: Rect, lines: &[Rect]) -> Option<bool> {
    let colours: Vec<(u8, u8, u8)> = points(field, lines).into_iter().filter_map(|(x, y)| pixel(x, y)).collect();
    // Fewer than three readings is a guess.
    if colours.len() < 3 { None } else { dark_from(&colours) }
}

/// The Windows app theme (Settings > Personalization > Colors > app mode): true for dark. Light when it can't be read, which is also
/// what Windows does without the value.
pub fn system_dark() -> bool {
    let mut value = 1u32;
    let mut size = 4u32;
    // SAFETY: `value` is the 4 bytes of a REG_DWORD, and `size` says so.
    let read = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"), w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut value as *mut u32 as *mut _), Some(&mut size))
    };
    read.is_ok() && value == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: (u8, u8, u8) = (255, 255, 255);
    const BLACK: (u8, u8, u8) = (0, 0, 0);

    #[test]
    fn the_threshold_is_the_extensions() {
        assert!(!is_dark(WHITE));
        assert!(is_dark(BLACK));
        assert!(is_dark((27, 26, 23))); // the ink
        assert!(!is_dark((237, 229, 214))); // the page
        // 0.299 R + 0.587 G + 0.114 B = 127.x is dark, 128 is not: mid-grey 128 is light, 127 dark.
        assert!(!is_dark((128, 128, 128)));
        assert!(is_dark((127, 127, 127)));
        // Green weighs most: pure green (150) is light, pure red (76) and pure blue (29) are dark.
        assert!(!is_dark((0, 255, 0)));
        assert!(is_dark((255, 0, 0)));
        assert!(is_dark((0, 0, 255)));
    }

    #[test]
    fn the_median_ignores_samples_that_landed_on_text() {
        // A light page with 3 dark text pixels in 12.
        let mut s = vec![WHITE; 9];
        s.extend([BLACK; 3]);
        assert_eq!(dark_from(&s), Some(false));
        // A dark page with light text.
        let mut s = vec![BLACK; 9];
        s.extend([WHITE; 3]);
        assert_eq!(dark_from(&s), Some(true));
        assert_eq!(dark_from(&[]), None);
        assert_eq!(dark_from(&[BLACK]), Some(true));
        // An even split sits at the average of the middle two: 127.5 is dark.
        assert_eq!(dark_from(&[BLACK, WHITE]), Some(true));
    }

    #[test]
    fn the_points_are_inside_the_field_and_off_the_text() {
        let field = Rect { left: 100, top: 50, width: 400, height: 200 };
        let all = points(field, &[]);
        assert_eq!(all.len(), 12);
        assert!(all.iter().all(|&(x, y)| (100..500).contains(&x) && (50..250).contains(&y)));
        // A line across the middle row leaves the other eight.
        let line = Rect { left: 100, top: 140, width: 400, height: 20 };
        let off = points(field, &[line]);
        assert_eq!(off.len(), 8);
        assert!(off.iter().all(|&(_, y)| !(140..160).contains(&y)));
        // Lines everywhere: all points are used rather than none.
        let everywhere = Rect { left: 0, top: 0, width: 1000, height: 1000 };
        assert_eq!(points(field, &[everywhere]).len(), 12);
    }
}
