-- profiles schema: public profile data, preferences and social rewards.

CREATE TABLE profiles (
    user_id      UUID PRIMARY KEY,
    display_name TEXT NOT NULL CHECK (char_length(display_name) BETWEEN 1 AND 40),
    bio          TEXT NOT NULL DEFAULT '' CHECK (char_length(bio) <= 500),
    avatar_url   TEXT,
    visibility   TEXT NOT NULL DEFAULT 'visible' CHECK (visibility IN ('visible','hidden')),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE profile_interests (
    user_id  UUID NOT NULL REFERENCES profiles(user_id) ON DELETE CASCADE,
    interest TEXT NOT NULL CHECK (char_length(interest) BETWEEN 1 AND 40),
    PRIMARY KEY (user_id, interest)
);
CREATE INDEX profile_interests_interest_idx ON profile_interests (interest);

CREATE TABLE user_preferences (
    user_id      UUID PRIMARY KEY REFERENCES profiles(user_id) ON DELETE CASCADE,
    looking_for  TEXT[] NOT NULL DEFAULT '{}',
    age_min      INT NOT NULL DEFAULT 18 CHECK (age_min >= 18),
    age_max      INT NOT NULL DEFAULT 99 CHECK (age_max >= 18),
    discoverable BOOLEAN NOT NULL DEFAULT TRUE,
    languages    TEXT[] NOT NULL DEFAULT '{}',
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (age_min <= age_max)
);

CREATE TABLE badges (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    description TEXT NOT NULL,
    icon        TEXT NOT NULL
);

CREATE TABLE user_badges (
    user_id    UUID NOT NULL,
    badge_id   TEXT NOT NULL REFERENCES badges(id) ON DELETE CASCADE,
    awarded_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, badge_id)
);

CREATE TABLE quests (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    description  TEXT NOT NULL,
    reward_badge TEXT REFERENCES badges(id) ON DELETE SET NULL,
    target       INT NOT NULL DEFAULT 1 CHECK (target > 0)
);

CREATE TABLE quest_completions (
    user_id      UUID NOT NULL,
    quest_id     TEXT NOT NULL REFERENCES quests(id) ON DELETE CASCADE,
    progress     INT NOT NULL DEFAULT 0,
    completed_at TIMESTAMPTZ,
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, quest_id)
);

CREATE TABLE user_collectibles (
    user_id    UUID NOT NULL,
    collectible TEXT NOT NULL,
    earned_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, collectible)
);
