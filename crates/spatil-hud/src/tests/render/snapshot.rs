use super::*;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;

#[test]
fn a_see_through_picture_gets_its_own_colours_back() {
    // Blue at half strength, multiplied by it; nothing at all; solid. Then the row's padding.
    let row = [128, 0, 0, 128, 9, 9, 9, 0, 1, 2, 3, 255, 77, 77, 77, 77];
    assert_eq!(see_through_rows(&row, 3, 16, FORMAT).unwrap(), [0, 0, 255, 128, 0, 0, 0, 0, 3, 2, 1, 255]);
    assert_eq!(rgba_rows(&row, 3, 16, FORMAT).unwrap(), [0, 0, 128, 255, 9, 9, 9, 255, 3, 2, 1, 255]);
}
