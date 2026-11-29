//! QR codes (as SVG) for links shown on the TV, so they can be opened on a phone.
pub fn svg(text: &str) -> Option<String> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    Some(
        code.render::<qrcode::render::svg::Color>()
            .min_dimensions(200, 200)
            .dark_color(qrcode::render::svg::Color("#000000"))
            .light_color(qrcode::render::svg::Color("#ffffff"))
            .build(),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn makes_svg() {
        assert!(super::svg("https://developer.spotify.com/dashboard").unwrap().contains("<svg"));
    }
}
