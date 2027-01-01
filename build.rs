// Turns src/icon.png into a multi-size .ico and embeds it in the exe.
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::imageops::{overlay, FilterType};
use image::{ExtendedColorType, RgbaImage};

fn main() {
    println!("cargo:rerun-if-changed=src/icon.png");
    let source = image::open("src/icon.png").expect("cannot read src/icon.png");

    let frames: Vec<IcoFrame> = [16u32, 24, 32, 48, 64, 128, 256]
        .iter()
        .map(|&size| {
            // Keep the aspect ratio and centre on a transparent square.
            let small = source.resize(size, size, FilterType::Lanczos3).to_rgba8();
            let mut square = RgbaImage::new(size, size);
            let x = (size - small.width()) / 2;
            let y = (size - small.height()) / 2;
            overlay(&mut square, &small, x as i64, y as i64);
            IcoFrame::as_png(square.as_raw(), size, size, ExtendedColorType::Rgba8)
                .expect("cannot encode icon")
        })
        .collect();

    let ico = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("icon.ico");
    let file = std::fs::File::create(&ico).expect("cannot create icon.ico");
    IcoEncoder::new(file).encode_images(&frames).expect("cannot write icon.ico");

    winresource::WindowsResource::new()
        .set_icon(ico.to_str().unwrap())
        .compile()
        .expect("cannot embed the icon");
}