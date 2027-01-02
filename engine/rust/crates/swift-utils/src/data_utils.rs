pub trait FromNativeBytes: Sized {
    const SIZE: usize;
    fn from_ne_slice(bytes: &[u8]) -> Option<Self>;
}

macro_rules! impl_from_native_bytes {
    ($($t:ty),* $(,)?) => {$(
        impl FromNativeBytes for $t {
            const SIZE: usize = std::mem::size_of::<$t>();
            fn from_ne_slice(bytes: &[u8]) -> Option<Self> {
                Some(<$t>::from_ne_bytes(bytes.try_into().ok()?))
            }
        }
    )*};
}

impl_from_native_bytes!(u8, i8, u16, i16, u32, i32, u64, i64, f32, f64);

#[must_use]
pub fn to_array<T: FromNativeBytes>(data: &[u8]) -> Vec<T> {
    data.chunks_exact(T::SIZE)
        .filter_map(T::from_ne_slice)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_trailing_bytes_like_swift() {
        let d = [1u8, 2, 3, 4, 5, 6, 7];
        assert_eq!(to_array::<u16>(&d), [513, 1027, 1541]);
        assert_eq!(to_array::<u32>(&d), [67_305_985]);
        assert_eq!(to_array::<u8>(&d), d);
        assert!(to_array::<u16>(&[1]).is_empty());
        assert!(to_array::<u32>(&[]).is_empty());
    }
}
