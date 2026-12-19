//! Shared building blocks for every ChummaTag service: structured API errors,
//! validation helpers and pagination primitives.

pub mod error;
pub mod pagination;
pub mod phone;
pub mod time;

pub use error::{ApiError, ApiResult, ErrorBody};
pub use pagination::{Page, PageQuery};
pub use phone::normalize_phone;
pub use time::epoch_minute;
