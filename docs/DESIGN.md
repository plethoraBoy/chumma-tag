# Design System: Product UX and Visual Language

How the product applies the Laws of UX and its visual rules. Mobile tokens live
in `apps/mobile/rune/src/ui.rs`; screens consume shared tokens instead of
inventing per-screen colours or component styles.

## Colour psychology

Solid colours, two themes (light and dark), one semantic meaning per hue. The
same meaning holds in both themes; only the value changes. The palette is
intentionally restrained: deep ink and porcelain surfaces, periwinkle actions,
muted brass highlights, coral danger and mint success.

| Token | Hue | Meaning | Used for |
|---|---|---|---|
| `brand` | Periwinkle / indigo | Trust, security, focus | Primary actions, active navigation, selected chips, own chat bubbles |
| `on_brand` | Theme-paired ink / white | Readability | Text and icons on `brand` |
| `butter` | Muted brass | Attention and emphasis | Count pills, lightweight highlights and secondary identity accents |
| `coral` | Muted coral | Urgency and danger | Destructive actions, errors, emergency numbers and explicit encryption warnings |
| `mint` | Green | Safety, success, presence | Online dots, success banners, live discovery |
| `lilac` / `peach` / `mint_fill` | Muted pastels | Identity | Avatar accents only - never semantic |
| `surface` / `surface_alt` | Neutral | Calm ground | Cards, docks, fields |

Rules:

- Colour never carries meaning alone: every coloured state has a text label or
  an icon beside it ("Live", "Approved", "Not encrypted", "112").
- Coral is reserved for destructive or urgent things; it is never decorative.
- Brand is the only "do this" colour: one primary action per screen.
- Text on coloured fills always uses the paired `on_*` token
  (`on_brand`, `on_butter`, `on_pastel`), never an ad-hoc white or black.

## Laws of UX

| Law | What it asks | How ChummaTag applies it |
|---|---|---|
| Aesthetic-Usability Effect | Pretty reads as usable | One type scale, restrained surfaces, consistent 12–18 pt radii, deliberate spacing; polish is part of correctness |
| Choice Overload | Too many options overwhelm | Discover shows a single card at a time; one primary CTA; secondary actions are visually smaller |
| Chunking | Group information | Onboarding is one question per step; settings are cards by topic; phone numbers shown in groups |
| Cognitive Load | Minimise mental effort | Plain-language captions, defaults pre-filled (age 18-99), no jargon in the UI |
| Doherty Threshold | Feedback under ~400 ms | Press-scale on every control, springing tab highlight, loading states instead of empty ones while busy |
| Fitts's Law | Bigger, closer targets are faster | Primary actions remain 54 pt tall; compact controls remain at least 42 pt; the bottom dock has four equal, labeled targets |
| Flow | Immersion needs clear goals and feedback | One decision per screen, immediate confirmation banners, no dead ends (every empty state suggests the next step) |
| Goal-Gradient Effect | Effort rises near the goal | Five-step progress bars during onboarding with "Step X of 5" |
| Hick's Law | More choices, slower decisions | Two actions max per card; secondary actions demoted to small buttons |
| Jakob's Law | Users expect the familiar | Labeled bottom navigation, back button, switches, standard forms and explicit chat security state |
| Law of Common Region | Boundaries create groups | Every settings group is its own card; conversation and match lists are cards |
| Law of Proximity | Close means related | 8-14 pt inside a card, 14-16 pt between major sections; labels sit with their fields |
| Law of Prägnanz | Prefer the simplest reading | Flat solid shapes, one accent bar per section, no decorative noise |
| Law of Similarity | Look-alike means same role | Primary = brand fill everywhere; danger = coral everywhere |
| Law of Uniform Connectedness | Connected feels related | Icons sit inside their tab item; banners connect dot + text in one rounded region |
| Mental Model | Match what people expect | "Tag" / "Skip" are the only verbs in discovery; safety lives in Profile and the chat header; "Say hi" opens the matching conversation |
| Miller's Law | 7 ± 2 in working memory | Profile is sectioned into small cards; the chat header keeps the peer name and real encryption setup state visible |
| Occam's Razor | Fewest assumptions | One path per goal; API endpoint overrides are visible only in debug builds |
| Paradox of the Active User | People skip manuals | Onboarding asks one thing at a time and allows "Skip for now" |
| Pareto Principle | 20% of features, 80% of value | The core loop (Discover → Tag → Chat) is the default screen and first tab |
| Parkinson's Law | Work fills the time | Not applicable in-app (no time budgeted tasks) |
| Peak-End Rule | Judge by peak and end | Success banners ("We sent you a code.") and expressive empty states close each moment |
| Postel's Law | Liberal input, strict output | Phone formatting, birthdate separators and a swapped age range are normalised instead of rejected |
| Selective Attention | Focus on goals, filter the rest | Notices appear only as one banner; the sync or device-review state replaces the header status rather than stacking |
| Serial Position Effect | First and last stick | Primary CTA is last in each form; the most-used tab is first, the profile last |
| Tesler's Law | Complexity has to live somewhere | Validation and defaults live in the client and server, not in the user's head |
| Von Restorff Effect | The different one is remembered | Exactly one dominant brand-filled action per screen; brass is a restrained count/highlight accent |
| Working Memory | Keep needed context on screen | OTP screen repeats the number; safety panel repeats device ids with each fingerprint |
| Zeigarnik Effect | Unfinished tasks stick | Unread "n new" pills, pending-device banner, onboarding progress |

## Motion

Motion is feedback, not decoration: 100 ms ease-out on press, 160 ms on
release, a snappy spring for the switch knob and tab highlight, a 160/100 ms
fade for tab content, banners and new chat bubbles. Rune honours Reduce Motion
automatically, and no motion runs on unprompted (poll-driven) commits.
