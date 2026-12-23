//! Optional cloud uploads. Clips stay local unless the user enables a provider.
#[cfg(feature = "google-drive")]
pub mod appwrite;
pub mod credentials;
#[cfg(feature = "google-drive")]
pub mod google_drive;
#[cfg(feature = "google-drive")]
pub mod oauth;
#[cfg(feature = "sqlite-queue")]
pub mod queue;
