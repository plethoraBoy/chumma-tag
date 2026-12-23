//! Shared building blocks for every ChummaTag service: structured API errors,
//! validation helpers and pagination primitives.

pub mod error;
pub mod extract;
pub mod pagination;
pub mod phone;
pub mod time;

pub use error::{ApiError, ApiResult, ErrorBody};
pub use extract::{ApiForm, ApiJson};
pub use pagination::{Page, PageQuery};
pub use phone::{normalize_phone, validate_phone};
pub use time::epoch_minute;

/// The shared validation engine, re-exported so services depend on one crate.
pub use chummatag_validation as validation;
