# Admin console experience

The admin console is a first-class part of ChummaTag's trust and safety product.
It should feel like a calm, dependable operations workspace rather than a
developer-only control panel.

## Visual direction

- Use a dark ink canvas with a persistent navigation rail on desktop.
- Keep mobile navigation compact, horizontal and scrollable.
- Use restrained cobalt/lavender for focus and primary actions; reserve green,
  amber and red for clear status meanings.
- Prefer clear typography, compact metadata, aligned tables and deliberate
  spacing over decorative gradients, excessive cards or oversized controls.
- Keep page content readable on wide displays and usable on narrow screens.

## Interaction and accessibility

- Give every page a clear primary heading and visible focus treatment.
- Provide a skip link so keyboard users can bypass navigation.
- Retain native form semantics, labels, browser validation and server-side
  POST handlers. No JavaScript framework or client-side dependency is required.
- Allow table content to scroll horizontally on small screens without breaking
  the rest of the page.
- Respect reduced-motion preferences.
- Keep existing routes, CSRF tokens, role checks and audited handlers intact.

## Engineering boundary

This console is intentionally server-rendered by Axum. Presentation changes
must not move authentication, authorization, moderation decisions or audit
logging into the browser. User-provided text must be escaped before insertion
into HTML, and dynamic CSS class names must be constrained to safe tokens.
