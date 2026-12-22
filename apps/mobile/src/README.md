# apps/mobile/src

Application-level code for the mobile app: screens' view models, hooks, and
UI components consumed by routes in `../app/`.

Rules:

- Presentation and application logic only. No sockets, protocol parsing, or
  transfer logic: those live in the Rust core (`crates/`).
- Native capabilities are reached only through typed wrappers around modules
  in `../modules/`.
