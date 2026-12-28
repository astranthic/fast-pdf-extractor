//! JBIG2 (ITU-T T.88), the way it stands in PDF files.

pub struct Bitmap;

impl Bitmap {
    pub fn gray(&self) -> Vec<u8> {
        Vec::new()
    }
}

pub fn decode(_globals: &[u8], _data: &[u8], _width: usize, _height: usize) -> Option<Bitmap> {
    None
}
