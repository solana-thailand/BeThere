//! The Release 4 site (.plans/045): the pages beside the landing and the
//! doors that join them. The shared frame is `pages::landing::frame`.

/// Link a Solana badge; the badges list on `/profile`.
pub mod badge_pair;
mod confirm_email;
/// The course page; public for `tests/site_course.rs`.
pub mod course;
/// The courses from the worker.
pub mod courses_data;
mod deposit_walk;
/// Pages, doors and the try band; public for `tests/site_pages.rs`.
pub mod doors;
mod events;
/// The page head in the still room; public for `tests/site_heads.rs`.
pub mod head;
mod learn;
/// The open events and the empty state.
pub mod open_events;
mod organizers;
/// The planning tile; public for `tests/site_plan.rs`.
pub mod plan;
mod record;
/// The "I showed up" share control (SG4).
pub mod share_showed;
mod showed;
mod sponsors;
/// The "email me when it opens" form.
pub mod subscribe;
mod unsubscribe;

pub use badge_pair::{BadgePairPage, LinkedBadges};
pub use confirm_email::ConfirmEmailPage;
pub use course::CoursePage;
pub use events::{DiscoverRedirect, EventsPage};
pub use organizers::Organizers;
pub use record::RecordPage;
pub use showed::ShowedPageView;
pub use sponsors::SponsorsPage;
pub use unsubscribe::UnsubscribePage;
