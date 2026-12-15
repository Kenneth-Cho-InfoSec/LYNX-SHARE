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
        // a negative size is the same as none
        scale_bgra(&src, -2, 1, 4, &mut dst, 1, 1, 4);
        assert_eq!(dst, [7; 4]);
        scale_bgra(&src, 1, 1, 4, &mut dst, 1, -1, 4);
        assert_eq!(dst, [7; 4]);
    }

    #[test]
    fn same_size_copies_only_the_row_and_leaves_the_padding() {
        // src / dst strides are 12 for 2 pixels of 8 useful bytes: the padding stays as it was
        let src = [1u8, 2, 3, 9, 4, 5, 6, 9, 9, 9, 9, 9, 7, 8, 9, 9, 10, 11, 12, 9, 9, 9, 9, 9];
        let mut dst = [0x77u8; 24];
        scale_bgra(&src, 2, 2, 12, &mut dst, 2, 2, 12);
        assert_eq!(&dst[0..8], [1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(&dst[8..12], [0x77; 4]);
        assert_eq!(&dst[12..20], [7, 8, 9, 255, 10, 11, 12, 255]);
        assert_eq!(&dst[20..24], [0x77; 4]);
    }

    #[test]
    fn shrinking_uses_the_floor_buckets_and_the_last_one_is_bigger() {
        // 4 -> 3: x0 is 0,1,2,4; the last target pixel covers two source pixels
        let src = [10u8, 0, 0, 0, 20, 0, 0, 0, 30, 0, 0, 0, 40, 0, 0, 0];
        let mut dst = [0u8; 12];
        scale_bgra(&src, 4, 1, 16, &mut dst, 3, 1, 12);
        assert_eq!(dst, [10, 0, 0, 255, 20, 0, 0, 255, 35, 0, 0, 255]);
    }

    #[test]
    fn a_wide_shrink_samples_every_other_pixel() {
        // 6 -> 1: stepX = max(1, 6/2) = 3, so the source is read at 0 and 3, not 0..5
        let src = [10u8, 0, 0, 0, 20, 0, 0, 0, 30, 0, 0, 0, 40, 0, 0, 0, 50, 0, 0, 0, 60, 0, 0, 0];
        let mut dst = [0u8; 4];
        scale_bgra(&src, 6, 1, 24, &mut dst, 1, 1, 4);
        assert_eq!(dst, [25, 0, 0, 255]); // (10 + 40) / 2
    }

    #[test]
    fn a_tall_shrink_samples_every_other_row() {
        // 6 rows -> 1: stepY = 3, so rows 0 and 3
        let mut src = [0u8; 24];
        for (i, v) in [10u8, 20, 30, 40, 50, 60].into_iter().enumerate() {
            src[i * 4] = v;
        }
        let mut dst = [0u8; 4];
        scale_bgra(&src, 1, 6, 4, &mut dst, 1, 1, 4);
        assert_eq!(dst, [25, 0, 0, 255]); // (10 + 40) / 2
    }

    #[test]
    fn growing_repeats_the_nearest_pixel() {
        // 2 -> 3: x0 is 0,0,1,2; the empty first bucket takes the nearest one
        let src = [10u8, 0, 0, 0, 20, 0, 0, 0];
        let mut dst = [0u8; 12];
        scale_bgra(&src, 2, 1, 8, &mut dst, 3, 1, 12);
        assert_eq!(dst, [10, 0, 0, 255, 10, 0, 0, 255, 20, 0, 0, 255]);
    }

    #[test]
    fn averages_truncate_and_row_padding_stays() {
        // 2 -> 1: (0 + 1) / 2 = 0 (integer division, not rounded); the dst padding is untouched
        let src = [0u8, 0, 0, 0, 1, 3, 0, 0];
        let mut dst = [9u8; 8];
        scale_bgra(&src, 2, 1, 8, &mut dst, 1, 1, 8);
        assert_eq!(&dst[0..4], [0, 1, 0, 255]); // (0 + 3) / 2 = 1 for green
        assert_eq!(&dst[4..8], [9; 4]);
    }
}
