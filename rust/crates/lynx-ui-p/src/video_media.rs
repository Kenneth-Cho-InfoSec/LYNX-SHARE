//! Scaling the decoded frames to the shown size. Port of `scaleBgra` in `src/ui/VideoMedia.cpp`.
//! The decoders, the frame thread and the sound tracks stay in the host.

// Scales BGRA rows (area average when shrinking, nearest when growing); `dst` is w × h × 4.
pub fn scale_bgra(
    src: &[u8],
    src_w: i32,
    src_h: i32,
    src_stride: usize,
    dst: &mut [u8],
    w: i32,
    h: i32,
    dst_stride: usize,
) {
    if src_w <= 0 || src_h <= 0 || w <= 0 || h <= 0 {
        return;
    }
    let (sw, sh, dw, dh) = (src_w as usize, src_h as usize, w as usize, h as usize);
    if sw == dw && sh == dh {
        for y in 0..dh {
            let d = y * dst_stride;
            let s = y * src_stride;
            dst[d..d + dw * 4].copy_from_slice(&src[s..s + dw * 4]);
            for x in 0..dw {
                dst[d + x * 4 + 3] = 255;
            }
        }
        return;
    }
    // each target pixel averages the source pixels whose centres fall in it (at least the nearest one)
    let mut x0 = vec![0usize; dw + 1];
    for (x, v) in x0.iter_mut().enumerate() {
        *v = x * sw / dw;
    }
    for y in 0..dh {
        let ya = y * sh / dh;
        let mut yb = (y + 1) * sh / dh;
        if yb <= ya {
            yb = ya + 1;
        }
        yb = yb.min(sh);
        let d = y * dst_stride;
        for x in 0..dw {
            let xa = x0[x];
            let mut xb = x0[x + 1];
            if xb <= xa {
                xb = xa + 1;
            }
            xb = xb.min(sw);
            // a step of up to 2 source pixels per axis while shrinking a lot
            let step_x = 1.max((xb - xa) / 2);
            let step_y = 1.max((yb - ya) / 2);
            let (mut b, mut g, mut r, mut n) = (0u32, 0u32, 0u32, 0u32);
            let mut sy = ya;
            while sy < yb {
                let row = sy * src_stride;
                let mut sx = xa;
                while sx < xb {
                    let px = row + sx * 4;
                    b += src[px] as u32;
                    g += src[px + 1] as u32;
                    r += src[px + 2] as u32;
                    n += 1;
                    sx += step_x;
                }
                sy += step_y;
            }
            dst[d + x * 4] = (b / n) as u8;
            dst[d + x * 4 + 1] = (g / n) as u8;
            dst[d + x * 4 + 2] = (r / n) as u8;
            dst[d + x * 4 + 3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_size_copies_and_forces_opaque() {
        let src = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let mut dst = [0u8; 8];
        scale_bgra(&src, 2, 1, 8, &mut dst, 2, 1, 8);
        assert_eq!(dst, [1, 2, 3, 255, 5, 6, 7, 255]);
    }

    #[test]
    fn shrinking_averages_the_covered_pixels() {
        // 2×2 source: two black, two white → one grey pixel
        let src = [0u8, 0, 0, 0, 255, 255, 255, 0, 0, 0, 0, 0, 255, 255, 255, 0];
        let mut dst = [0u8; 4];
        scale_bgra(&src, 2, 2, 8, &mut dst, 1, 1, 4);
        assert_eq!(dst, [127, 127, 127, 255]);
    }

    #[test]
    fn growing_takes_the_nearest_source_pixel() {
        let src = [10u8, 20, 30, 0, 40, 50, 60, 0];
        let mut dst = [0u8; 16];
        scale_bgra(&src, 2, 1, 8, &mut dst, 4, 1, 16);
        assert_eq!(dst, [10, 20, 30, 255, 10, 20, 30, 255, 40, 50, 60, 255, 40, 50, 60, 255]);
    }

    #[test]
    fn nothing_to_do_without_a_size() {
        let src = [0u8; 4];
        let mut dst = [7u8; 4];
        scale_bgra(&src, 0, 1, 4, &mut dst, 1, 1, 4);
        assert_eq!(dst, [7; 4]);
    }
}
