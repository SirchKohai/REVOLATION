//! Enregistrement et relecture de l'état complet d'une console.

pub struct Stream<'a> {
    buf: &'a mut Vec<u8>,
    pos: usize,
    load: bool,
}

impl<'a> Stream<'a> {
    pub fn saving(buf: &'a mut Vec<u8>) -> Self {
        Self { buf, pos: 0, load: false }
    }
    pub fn loading(buf: &'a mut Vec<u8>) -> Self {
        Self { buf, pos: 0, load: true }
    }
    pub fn is_loading(&self) -> bool {
        self.load
    }
    pub fn bytes(&mut self, b: &mut [u8]) {
        if self.load {
            if let Some(src) = self.buf.get(self.pos..self.pos + b.len()) {
                b.copy_from_slice(src);
            }
            self.pos += b.len();
        } else {
            self.buf.extend_from_slice(b);
        }
    }
}

pub trait Sync {
    fn sync(&mut self, s: &mut Stream);
}

macro_rules! ints {
    ($($t:ty),*) => {$(
        impl Sync for $t {
            fn sync(&mut self, s: &mut Stream) {
                let mut b = self.to_le_bytes();
                s.bytes(&mut b);
                *self = <$t>::from_le_bytes(b);
            }
        }
    )*};
}
ints!(u16, i16, u32, i32, u64, f32);

impl Sync for u8 {
    fn sync(&mut self, s: &mut Stream) {
        s.bytes(std::slice::from_mut(self));
    }
}
impl Sync for bool {
    fn sync(&mut self, s: &mut Stream) {
        let mut b = [*self as u8];
        s.bytes(&mut b);
        *self = b[0] != 0;
    }
}
impl<const N: usize> Sync for [u8; N] {
    fn sync(&mut self, s: &mut Stream) {
        s.bytes(self);
    }
}
impl Sync for Vec<u8> {
    fn sync(&mut self, s: &mut Stream) {
        s.bytes(self);
    }
}

#[macro_export]
macro_rules! sync_fields {
    ($s:expr, $me:expr; $($f:ident),* $(,)?) => { $( $crate::state::Sync::sync(&mut $me.$f, $s); )* };
}
