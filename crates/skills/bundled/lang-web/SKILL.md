---
name: lang-web
description: Practical guidance for front-end web work in HTML, CSS and browser JavaScript: semantic markup, accessible and responsive layouts, and safe DOM code. Use when writing or reviewing HTML, CSS or client-side JavaScript.
---

# Web front end (HTML, CSS, browser JS)

## HTML
- Use semantic elements (`header`, `nav`, `main`, `section`, `button`, `a`, `label`, `table` for tabular data). A clickable thing that does something is a `button`; one that navigates is an `a` with an `href`.
- Every form control needs a `label`; every image an `alt` (empty `alt=""` when decorative). Keep heading levels in order and set the page `lang`.
- Include `<meta name="viewport" content="width=device-width, initial-scale=1">`.

## CSS
- Prefer a small set of custom properties for colors, spacing and type sizes. Layout with flexbox and grid, not floats or absolute positioning.
- Design mobile first and widen with `min-width` media queries; use relative units (`rem`, `%`, `fr`, `clamp()`).
- Keep selectors shallow and specificity low; avoid `!important`. Never remove focus outlines without a visible replacement.
- Respect `prefers-reduced-motion` and `prefers-color-scheme` when you animate or theme.

## JavaScript in the browser
- Use `const`/`let`, modules, `async`/`await` and `fetch` with checks for `response.ok` and error handling.
- Never build HTML from untrusted strings with `innerHTML`; use `textContent` or create elements. Treat all external data as untrusted.
- Attach listeners instead of inline handlers; use event delegation for lists. Clean up listeners, timers and observers you create.
- Do not block the main thread with long loops; debounce input handlers and defer heavy work.

## Check
Open it at narrow and wide widths, tab through it with the keyboard, look for console errors, and run an accessibility check (such as Lighthouse or axe) when available.
