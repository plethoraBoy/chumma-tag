//! Idempotent development seed data. Never executed in production
//! (`SEED_DEV_DATA` defaults to false outside development).

use sqlx::postgres::PgPool;

pub const DEMO_USER_A: &str = "11111111-1111-4111-8111-111111111111";
pub const DEMO_USER_B: &str = "22222222-2222-4222-8222-222222222222";

pub async fn seed_dev(pool: &PgPool) -> anyhow::Result<()> {
    // --- demo identities ---------------------------------------------------
    for (id, phone, name) in [
        (DEMO_USER_A, "+15550100001", "Aria"),
        (DEMO_USER_B, "+15550100002", "Kai"),
    ] {
        sqlx::query(
            "INSERT INTO identity.users (id, phone, birthdate, adult_verified)
             VALUES ($1::uuid, $2, DATE '1996-04-12', TRUE)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(id)
        .bind(phone)
        .execute(pool)
        .await?;

        sqlx::query(
            "INSERT INTO profiles.profiles (user_id, display_name, bio)
             VALUES ($1::uuid, $2, $3)
             ON CONFLICT (user_id) DO NOTHING",
        )
        .bind(id)
        .bind(name)
        .bind(format!(
            "Hi! I'm {name}. I like meeting people where I already am."
        ))
        .execute(pool)
        .await?;

        sqlx::query(
            "INSERT INTO profiles.user_preferences (user_id) VALUES ($1::uuid)
             ON CONFLICT (user_id) DO NOTHING",
        )
        .bind(id)
        .execute(pool)
        .await?;
    }

    let interests: &[(&str, &str)] = &[
        (DEMO_USER_A, "coffee"),
        (DEMO_USER_A, "live-music"),
        (DEMO_USER_A, "books"),
        (DEMO_USER_A, "running"),
        (DEMO_USER_B, "coffee"),
        (DEMO_USER_B, "photography"),
        (DEMO_USER_B, "books"),
        (DEMO_USER_B, "cycling"),
    ];
    for (user, interest) in interests {
        sqlx::query(
            "INSERT INTO profiles.profile_interests (user_id, interest)
             VALUES ($1::uuid, $2) ON CONFLICT DO NOTHING",
        )
        .bind(user)
        .bind(interest)
        .execute(pool)
        .await?;
    }

    // --- social rewards ----------------------------------------------------
    let badges: &[(&str, &str, &str, &str)] = &[
        (
            "first-tag",
            "First Tag",
            "You sent your first Tag.",
            "spark",
        ),
        (
            "first-match",
            "Mutual Spark",
            "Your first mutual Tag.",
            "sparkles",
        ),
        (
            "first-friend",
            "New Friend",
            "You kept a conversation going.",
            "heart",
        ),
        (
            "good-neighbor",
            "Good Neighbor",
            "You were kind and respectful.",
            "sun",
        ),
        (
            "quest-starter",
            "Quest Starter",
            "You completed your first quest.",
            "compass",
        ),
    ];
    for (id, name, desc, icon) in badges {
        sqlx::query(
            "INSERT INTO profiles.badges (id, name, description, icon) VALUES ($1,$2,$3,$4)
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(id)
        .bind(name)
        .bind(desc)
        .bind(icon)
        .execute(pool)
        .await?;
    }

    let quests: &[(&str, &str, &str, Option<&str>, i32)] = &[
        (
            "complete-profile",
            "Show yourself",
            "Finish your profile so people know who they're tagging.",
            Some("quest-starter"),
            1,
        ),
        (
            "first-tag",
            "Send a Tag",
            "Tag one crossed path.",
            Some("first-tag"),
            1,
        ),
        (
            "first-match",
            "Meet in the middle",
            "Reach a mutual Tag.",
            Some("first-match"),
            1,
        ),
    ];
    for (id, name, desc, badge, target) in quests {
        sqlx::query(
            "INSERT INTO profiles.quests (id, name, description, reward_badge, target)
             VALUES ($1,$2,$3,$4,$5) ON CONFLICT (id) DO NOTHING",
        )
        .bind(id)
        .bind(name)
        .bind(desc)
        .bind(badge)
        .bind(target)
        .execute(pool)
        .await?;
    }

    tracing::info!("development seed data ensured");
    Ok(())
}
