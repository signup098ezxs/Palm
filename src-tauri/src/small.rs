//! Small copies of mod pictures for lists. A mod's own page shows the full picture.
use std::io::Cursor;

use anyhow::{Result, ensure};
use image::{
    AnimationDecoder, DynamicImage, ImageDecoder, ImageEncoder, Limits,
    codecs::{
        gif::GifDecoder,
        jpeg::{JpegDecoder, JpegEncoder},
        png::{PngDecoder, PngEncoder},
        webp::WebPDecoder,
    },
    imageops::FilterType,
};

/// About twice what a row, a tile and a large tile show, so they stay sharp on a scaled screen. As in ui.tsx.
pub const WIDTHS: [u32; 3] = [240, 560, 800];

/// What the file of a copy ends in.
pub fn ending(width: u32) -> String {
    format!("small{width}")
}

/// A picture that is narrow enough already is only packed anew above this many bytes.
const LIGHT: usize = 150 << 10;

/// Does it move? Only those kinds a browser plays.
pub fn moves(b: &[u8]) -> bool {
    match b {
        [b'G', b'I', b'F', ..] => true,
        [0x89, b'P', b'N', b'G', ..] => PngDecoder::new(Cursor::new(b)).and_then(|d| d.is_apng()).unwrap_or(false),
        [b'R', b'I', b'F', b'F', ..] => WebPDecoder::new(Cursor::new(b)).is_ok_and(|d| d.has_animation()),
        _ => false,
    }
}

/// A moving picture at `width`, still moving, as WebP. The picture itself when that would not be lighter.
pub fn moving(b: &[u8], width: u32) -> Result<Vec<u8>> {
    use webp_animation::{Encoder, EncoderOptions, EncodingConfig};
    let c = Cursor::new(b);
    let (size, frames) = match b {
        [b'G', ..] => GifDecoder::new(c).map(|d| (d.dimensions(), d.into_frames()))?,
        [0x89, ..] => PngDecoder::new(c).and_then(|d| Ok((d.dimensions(), d.apng()?.into_frames())))?,
        _ => WebPDecoder::new(c).map(|d| (d.dimensions(), d.into_frames()))?,
    };
    // A tiny file can claim to be a huge picture.
    ensure!(size.0 > 0 && size.1 > 0 && u64::from(size.0) * u64::from(size.1) <= 16 << 20, "Too large a picture");
    let w = size.0.min(width);
    let h = (u64::from(size.1) * u64::from(w) / u64::from(size.0)).max(1) as u32;
    let options = EncoderOptions { encoding_config: Some(EncodingConfig::new_lossy(80.0)), ..Default::default() };
    let mut out = Encoder::new_with_options((w, h), options)?;
    let mut at = 0f64;
    for f in frames {
        let f = f?;
        let (n, d) = f.delay().numer_denom_ms();
        let p = DynamicImage::from(f.into_buffer()).resize_exact(w, h, FilterType::CatmullRom);
        out.add_frame(p.to_rgba8().as_raw(), at as i32)?;
        at += f64::from(n) / f64::from(d.max(1));
        ensure!(at < 600_000.0, "Too long a picture");
    }
    let made = out.finalize(at as i32)?;
    Ok(if made.len() < b.len() { made.to_vec() } else { b.to_vec() })
}

/// A copy `width` wide. `None` when the picture is light already, moves, or is a kind Palm leaves alone.
pub fn copy(b: &[u8], width: u32) -> Result<Option<Vec<u8>>> {
    let c = Cursor::new(b);
    match b {
        [0x89, b'P', b'N', b'G', ..] => {
            let d = PngDecoder::new(c)?;
            if d.is_apng()? { Ok(None) } else { shrink(d, b, width) }
        }
        [0xFF, 0xD8, ..] => shrink(JpegDecoder::new(c)?, b, width),
        [b'R', b'I', b'F', b'F', ..] => {
            let d = WebPDecoder::new(c)?;
            if d.has_animation() { Ok(None) } else { shrink(d, b, width) }
        }
        _ => Ok(None),
    }
}

fn shrink(mut d: impl ImageDecoder, b: &[u8], width: u32) -> Result<Option<Vec<u8>>> {
    if d.dimensions().0 <= width && b.len() <= LIGHT {
        return Ok(None);
    }
    // A tiny file can claim to be a huge picture.
    let mut limits = Limits::default();
    limits.max_alloc = Some(256 << 20);
    limits.reserve(d.total_bytes())?;
    d.set_limits(limits)?;
    let (turn, colours) = (d.orientation()?, d.icc_profile()?);
    // The copy is made in red, green and blue; a profile for grey or print colours would not fit it.
    if colours.as_ref().is_some_and(|c| c.get(16..20) != Some(b"RGB ")) {
        return Ok(None);
    }
    let mut p = DynamicImage::from_decoder(d)?;
    p.apply_orientation(turn);
    let narrow = p.width() <= width;
    if !narrow {
        p = p.resize(width, u32::MAX, FilterType::CatmullRom);
    }
    let mut out = vec![];
    let clear = p.color().has_alpha() && p.to_rgba8().pixels().any(|x| x[3] < 255);
    if clear {
        let mut e = PngEncoder::new(&mut out);
        if let Some(c) = colours {
            let _ = e.set_icc_profile(c);
        }
        DynamicImage::from(p.to_rgba8()).write_with_encoder(e)?;
    } else {
        let mut e = JpegEncoder::new_with_quality(&mut out, 92);
        if let Some(c) = colours {
            let _ = e.set_icc_profile(c);
        }
        DynamicImage::from(p.to_rgb8()).write_with_encoder(e)?;
    }
    // Kept as its own copy, so it is not unpacked again each time.
    Ok(Some(if narrow && out.len() >= b.len() { b.to_vec() } else { out }))
}

#[cfg(test)]
mod tests {
    use image::{ImageFormat, Rgba, RgbaImage};

    use super::*;

    fn picture(w: u32, h: u32, alpha: u8, kind: ImageFormat) -> Vec<u8> {
        let p = DynamicImage::from(RgbaImage::from_pixel(w, h, Rgba([200, 40, 90, alpha])));
        let p = if kind == ImageFormat::Jpeg { p.to_rgb8().into() } else { p };
        let mut out = Cursor::new(vec![]);
        p.write_to(&mut out, kind).unwrap();
        out.into_inner()
    }

    #[test]
    fn wide_pictures_get_a_small_copy() {
        for kind in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
            let small = copy(&picture(1600, 900, 255, kind), 800).unwrap().unwrap();
            assert_eq!(image::guess_format(&small).unwrap(), ImageFormat::Jpeg);
            let p = image::load_from_memory(&small).unwrap();
            assert_eq!((p.width(), p.height()), (800, 450));
            let x = p.to_rgb8()[(400, 200)];
            assert!(x[0].abs_diff(200) < 4 && x[1].abs_diff(40) < 4 && x[2].abs_diff(90) < 4, "{x:?}");
        }
    }

    #[test]
    fn see_through_pictures_stay_see_through() {
        let small = copy(&picture(1600, 900, 100, ImageFormat::Png), 800).unwrap().unwrap();
        assert_eq!(image::load_from_memory(&small).unwrap().to_rgba8()[(5, 5)][3], 100);
    }

    #[test]
    fn small_moving_and_other_pictures_are_left_alone() {
        assert!(copy(&picture(800, 600, 255, ImageFormat::Png), 800).unwrap().is_none());
        // Narrow but heavy: packed anew at its own size.
        let noise = RgbaImage::from_fn(600, 400, |x, y| Rgba([(x * y) as u8, (x * x + y) as u8, (y * y + x) as u8, 255]));
        let mut heavy = Cursor::new(vec![]);
        noise.write_to(&mut heavy, ImageFormat::Png).unwrap();
        let light = copy(heavy.get_ref(), 800).unwrap().unwrap();
        assert!(light.len() < heavy.get_ref().len() && image::load_from_memory(&light).unwrap().width() == 600);
        assert!(copy(b"GIF89a and the rest", 800).unwrap().is_none());
        assert!(copy(b"<svg></svg>", 800).unwrap().is_none());
        // The part that says a PNG moves, put in right after the header.
        let mut png = picture(1600, 900, 255, ImageFormat::Png);
        let mut part = b"acTL\0\0\0\x02\0\0\0\0".to_vec();
        part.extend(crc(&part).to_be_bytes());
        png.splice(33..33, [0, 0, 0, 8].into_iter().chain(part));
        assert!(copy(&png, 800).unwrap().is_none() && moves(&png));
        assert!(copy(&picture(1600, 900, 255, ImageFormat::Jpeg)[..200], 800).is_err());
    }

    #[test]
    fn a_moving_picture_gets_smaller_and_still_moves_as_long() {
        use image::{Delay, Frame, codecs::gif::GifEncoder};
        let mut gif = vec![];
        let mut e = GifEncoder::new(&mut gif);
        for i in 0..5u32 {
            let p = RgbaImage::from_fn(900, 500, |x, y| Rgba([(x * 7 ^ y * 3) as u8, (y + i * 40) as u8, (x + i * 90) as u8, 255]));
            e.encode_frame(Frame::from_parts(p, 0, 0, Delay::from_numer_denom_ms(120, 1))).unwrap();
        }
        drop(e);
        assert!(moves(&gif) && !moves(&picture(10, 10, 255, ImageFormat::WebP)));
        let small = moving(&gif, 240).unwrap();
        assert!(moves(&small) && small.len() < gif.len());
        let d = WebPDecoder::new(Cursor::new(&small[..])).unwrap();
        assert_eq!(d.dimensions(), (240, 133));
        let took: Vec<_> = d.into_frames().map(|f| f.unwrap().delay().numer_denom_ms().0).collect();
        assert_eq!(took, [120; 5]);
        assert!(moving(b"GIF89a and the rest", 240).is_err());
    }

    /// Copies of real pictures to look at. PALM_PICTURES is a folder with them; the copies go into its `out`.
    #[test]
    #[ignore = "works on real pictures"]
    fn copies_to_look_at() {
        let from = std::path::PathBuf::from(std::env::var("PALM_PICTURES").unwrap());
        std::fs::create_dir_all(from.join("out")).unwrap();
        for f in std::fs::read_dir(&from).unwrap().flatten().filter(|f| f.path().is_file()) {
            let b = std::fs::read(f.path()).unwrap();
            for w in WIDTHS {
                let t = std::time::Instant::now();
                let c = if moves(&b) { moving(&b, w).map(Some) } else { copy(&b, w) };
                let name = f.file_name().into_string().unwrap();
                match c {
                    Ok(Some(c)) => {
                        println!("== {name} {w}: {} KB -> {} KB in {:?}", b.len() >> 10, c.len() >> 10, t.elapsed());
                        std::fs::write(from.join("out").join(format!("{name}.{w}")), c).unwrap();
                    }
                    other => println!("== {name} {w}: {} KB, {other:?}", b.len() >> 10),
                }
            }
        }
    }

    fn crc(b: &[u8]) -> u32 {
        !b.iter().fold(!0, |c, x| (0..8).fold(c ^ u32::from(*x), |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }))
    }
}
