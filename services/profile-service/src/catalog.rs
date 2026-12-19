//! Curated catalogues. Interests are validated against this list so profile
//! fields stay clean and predictable.

use chummatag_contracts::Interest;

pub const INTERESTS: &[(&str, &str, &str)] = &[
    ("coffee", "Coffee", "☕"),
    ("books", "Books", "📚"),
    ("live-music", "Live music", "🎵"),
    ("running", "Running", "🏃"),
    ("cycling", "Cycling", "🚲"),
    ("photography", "Photography", "📷"),
    ("cooking", "Cooking", "🍳"),
    ("board-games", "Board games", "🎲"),
    ("art", "Art", "🎨"),
    ("films", "Films", "🎬"),
    ("hiking", "Hiking", "🥾"),
    ("yoga", "Yoga", "🧘"),
    ("tech", "Tech", "💻"),
    ("language-exchange", "Language exchange", "🗣"),
    ("volunteering", "Volunteering", "🤝"),
    ("concerts", "Concerts", "🎤"),
    ("museums", "Museums", "🏛"),
    ("food-markets", "Food markets", "🥘"),
    ("skateboarding", "Skateboarding", "🛹"),
    ("climbing", "Climbing", "🧗"),
];

pub fn interest_catalog() -> Vec<Interest> {
    INTERESTS
        .iter()
        .map(|(id, label, emoji)| Interest {
            id: (*id).into(),
            label: (*label).into(),
            emoji: (*emoji).into(),
        })
        .collect()
}

pub fn is_known_interest(id: &str) -> bool {
    INTERESTS.iter().any(|(known, _, _)| *known == id)
}

pub const LOOKING_FOR: &[&str] = &["friends", "chat", "activities", "community"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_ids_are_unique() {
        let mut ids: Vec<_> = INTERESTS.iter().map(|(id, _, _)| *id).collect();
        let len = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), len);
        assert!(is_known_interest("coffee"));
        assert!(!is_known_interest("tracking-strangers"));
    }
}
