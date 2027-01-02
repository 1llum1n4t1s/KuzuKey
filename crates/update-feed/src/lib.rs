pub mod feed;
pub mod http;
pub mod installed;
pub mod manual;
pub mod version;

pub const TEST_BUILD: bool = cfg!(feature = "update-test");
