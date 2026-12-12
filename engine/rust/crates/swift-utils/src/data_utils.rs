//! `DataUtils.swift`: `Data.toArray(of:)`。

/// バイト列をネイティブのバイト順で読み取れる数値型。
pub trait FromNativeBytes: Sized {
    /// 1 要素のバイト数（`MemoryLayout<T>.size`）。
    const SIZE: usize;
    /// ちょうど `SIZE` バイトから 1 要素を作る。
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

/// `Data.toArray(of:)`: バイト列を `T` の配列として読む。
///
/// 端数のバイト（`count / size` で切り捨てた残り）は捨てる。空のデータは空の配列になる
/// （Swift で実測: `Data().toArray(of: UInt32.self)` は `[]`）。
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
    fn empty_data_gives_empty_array() {
        assert!(to_array::<u32>(&[]).is_empty());
    }

    #[test]
    fn truncates_trailing_bytes_like_swift() {
        // Swift 実測: Data([1..7]) -> UInt16: [513, 1027, 1541], UInt32: [67305985], UInt8: 全部, Data([1]) -> UInt16: []
        let d = [1u8, 2, 3, 4, 5, 6, 7];
        assert_eq!(to_array::<u16>(&d), [513, 1027, 1541]);
        assert_eq!(to_array::<u32>(&d), [67_305_985]);
        assert_eq!(to_array::<u8>(&d), d);
        assert!(to_array::<u16>(&[1]).is_empty());
    }

    #[test]
    fn reads_other_widths() {
        let bytes = 1.5f32.to_ne_bytes();
        assert_eq!(to_array::<f32>(&bytes), [1.5]);
        let bytes = (-2i64).to_ne_bytes();
        assert_eq!(to_array::<i64>(&bytes), [-2]);
    }
}
