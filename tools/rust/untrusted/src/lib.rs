//! untrusted 0.5.1 can no longer be downloaded. The 2018 code only uses it to wrap a slice of bytes.
#[derive(Clone, Copy, Debug)]
pub struct Input<'a>(&'a [u8]);
impl<'a> Input<'a> {
    pub fn from(bytes: &'a [u8]) -> Self {
        Input(bytes)
    }
    pub fn as_slice_less_safe(&self) -> &'a [u8] {
        self.0
    }
}
