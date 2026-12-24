//! EMF and WMF images, the vector formats of Windows, converted to SVG.

/// SVG of an EMF or WMF image, or of their compressed forms (EMZ, WMZ). `None`
/// when it cannot be read, or shows nothing.
pub fn to_svg(_data: &[u8]) -> Option<Vec<u8>> {
    None
}
