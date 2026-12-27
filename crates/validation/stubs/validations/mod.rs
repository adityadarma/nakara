//! Validation rules, one struct per file. `make:validation <name>` adds a file
//! here and declares it. Take the struct in a handler as `ValidJson<T>` or
//! `ValidMultipart<T>`, or call `.validate()` on a `Form<T>`.
