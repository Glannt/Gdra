//! Westfeld–Pfitzmann chi-square attack on LSB embedding (docs §3.8). Replacing least significant bits with
//! message bits makes the counts of each value pair (2k, 2k+1) equal. Returns p in [0, 1]:
//! near 1 = pairs are suspiciously equal (likely embedding), near 0 = natural.
pub fn lsb_chi_square(img: &image::RgbImage) -> f64 {
    let mut hist = [0u64; 256];
    for v in img.as_raw() { hist[*v as usize] += 1; }
    let (mut chi, mut df) = (0.0, 0usize);
    for k in 0..128 {
        let (a, b) = (hist[2 * k] as f64, hist[2 * k + 1] as f64);
        let expected = (a + b) / 2.0;
        if expected < 5.0 { continue; } // too few samples for the chi-square approximation
        chi += (a - expected).powi(2) / expected;
        df += 1;
    }
    if df < 10 { return 0.0; } // flat graphics: nothing to measure
    1.0 - chi2_cdf(chi, (df - 1) as f64)
}

/// Wilson–Hilferty normal approximation; accurate to ~1e-3 for df >= 10.
fn chi2_cdf(x: f64, k: f64) -> f64 {
    let s = 2.0 / (9.0 * k);
    let z = ((x / k).cbrt() - (1.0 - s)) / s.sqrt();
    0.5 * (1.0 + erf(z / std::f64::consts::SQRT_2))
}

/// Abramowitz & Stegun 7.1.26 (max error 1.5e-7).
fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let y = 1.0 - (((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736) * t + 0.254_829_592) * t * (-x * x).exp();
    if x >= 0.0 { y } else { -y }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_lsb_embedding() {
        // Smooth natural-like image: values follow a gradient, so pair counts are uneven.
        let clean = image::RgbImage::from_fn(256, 256, |x, y| image::Rgb([(x / 2 + y / 4) as u8 & 0xFE | ((x * y) % 7 == 0) as u8, (y / 2) as u8, 90]));
        let mut seed = 7u64;
        let stego = image::RgbImage::from_fn(256, 256, |x, y| {
            let p = clean.get_pixel(x, y).0;
            let mut bit = || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; (seed & 1) as u8 };
            image::Rgb([p[0] & 0xFE | bit(), p[1] & 0xFE | bit(), p[2] & 0xFE | bit()])
        });
        assert!(lsb_chi_square(&clean) < 0.05, "clean {}", lsb_chi_square(&clean));
        assert!(lsb_chi_square(&stego) > 0.9, "stego {}", lsb_chi_square(&stego));
        assert!((chi2_cdf(30.0, 30.0) - 0.53).abs() < 0.02);
    }
}
