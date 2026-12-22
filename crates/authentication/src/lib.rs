//! Authentication and authorization primitives shared by every service:
//! access-token issuance and verification (single HS256 flow, pinned issuer,
//! audience and algorithm), OTP and password hashing, admin TOTP MFA, and the
//! auth middleware/extractors.

pub mod extract;
pub mod internal;
pub mod jwt;
pub mod otp;
pub mod password;
pub mod totp;

pub use extract::{check_session, require_auth, AuthUser};
pub use internal::{
    require_internal, with_internal_scope, InternalAuth, InternalCaller, Scope,
    INTERNAL_TOKEN_HEADER,
};
pub use jwt::TokenService;
pub use otp::{generate_otp, hash_otp, verify_otp};
pub use password::{hash_password, verify_password};
