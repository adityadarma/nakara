//! The `serde_json` names an application uses with the framework: `json!`
//! for handler bodies and view data, `Value` and `Map` for job payloads and
//! responses. An application imports them from here and needs no
//! `serde_json` dependency of its own.
//!
//! ```
//! use nakara_core::json::{Value, json};
//!
//! let body: Value = json!({ "id": 1, "tags": ["a", "b"] });
//! assert_eq!(body["tags"][1], "b");
//! ```

pub use serde_json::{
    Error, Map, Number, Value, from_slice, from_str, from_value, json, to_string, to_value, to_vec,
};
