use super::*;

#[test]
fn no_viewport_is_the_whole_buffer_at_its_size() {
    assert_eq!(surface_view(None, None, (640, 480)), ([0.0, 0.0, 1.0, 1.0], (640, 480)));
}

#[test]
fn a_source_crops_and_a_destination_sizes() {
    let src = Rectangle::new((50.0, 25.0).into(), (100.0, 50.0).into());
    let (crop, size) = surface_view(Some(src), Some((400, 300).into()), (200, 100));
    assert_eq!(crop, [0.25, 0.25, 0.5, 0.5]);
    assert_eq!(size, (400, 300));
    // Without a destination, the cropped region keeps its own size.
    assert_eq!(surface_view(Some(src), None, (200, 100)).1, (100, 50));
    // A single pixel stretched to a destination.
    assert_eq!(surface_view(None, Some((1920, 1080).into()), (1, 1)), ([0.0, 0.0, 1.0, 1.0], (1920, 1080)));
}

#[test]
fn the_crop_sits_inside_a_padded_texture() {
    // A dmabuf padded to 1024 for 800 used pixels scales its UVs by 0.78125.
    let (offset, scale) = spatil_hud::render::texture::crop_uv([0.25, 0.0, 0.5, 1.0], [0.78125, 1.0]);
    assert_eq!(offset, [0.1953125, 0.0]);
    assert_eq!(scale, [0.390625, 1.0]);
}

#[test]
fn a_buffer_scale_divides_the_surface_size() {
    assert_eq!(logical_buffer((1600, 1200), 2), (800, 600));
    assert_eq!(logical_buffer((800, 600), 1), (800, 600));
    // A scale-2 source crop is in surface units: half the scaled buffer.
    let src = Rectangle::new((0.0, 0.0).into(), (400.0, 300.0).into());
    assert_eq!(surface_view(Some(src), None, logical_buffer((1600, 1200), 2)), ([0.0, 0.0, 0.5, 0.5], (400, 300)));
}
