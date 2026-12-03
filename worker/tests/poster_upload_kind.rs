//! Posters are untrusted input once outside companies organize events.
//! Only PNG, JPEG and WebP are stored, and the bytes must match the label.
//! An SVG can run script on this origin, so it is refused even when labelled
//! as one, and even when it claims to be a PNG.

use event_checkin_domain::image_kind::ImageKind;
use event_checkin_worker::storage::poster_kind;

const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D,
];
const JPEG: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F', 0, 1,
];
const WEBP: &[u8] = b"RIFF\x24\x00\x00\x00WEBPVP8 ";
const SVG: &[u8] =
    b"<svg xmlns='http://www.w3.org/2000/svg'><script href='https://unpkg.com/x/y.js'/></svg>";

#[test]
fn real_images_with_matching_labels_are_accepted() {
    assert_eq!(poster_kind("image/png", PNG), Ok(ImageKind::Png));
    assert_eq!(poster_kind("image/jpeg", JPEG), Ok(ImageKind::Jpeg));
    assert_eq!(poster_kind("image/jpg", JPEG), Ok(ImageKind::Jpeg));
    assert_eq!(poster_kind("image/webp", WEBP), Ok(ImageKind::Webp));
    assert_eq!(
        poster_kind("IMAGE/PNG; charset=binary", PNG),
        Ok(ImageKind::Png)
    );
}

#[test]
fn svg_is_refused_by_label() {
    let err = poster_kind("image/svg+xml", SVG).unwrap_err();
    assert!(err.contains("unsupported"), "{err}");
}

#[test]
fn svg_bytes_under_an_image_label_are_refused() {
    assert!(poster_kind("image/png", SVG).is_err());
    assert!(poster_kind("image/webp", SVG).is_err());
}

#[test]
fn a_label_that_disagrees_with_the_bytes_is_refused() {
    let err = poster_kind("image/png", JPEG).unwrap_err();
    assert!(err.contains("image/jpeg"), "{err}");
}

#[test]
fn empty_or_unlabelled_bodies_are_refused() {
    assert!(poster_kind("", PNG).is_err());
    assert!(poster_kind("image/png", &[]).is_err());
}
