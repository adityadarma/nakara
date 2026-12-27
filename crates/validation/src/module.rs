use nakara_core::Provider;

/// Registers `make:validation`. Validation needs no services, so this
/// provider binds nothing. `nakara add validation` lists it once in
/// `providers/mod.rs`.
#[derive(Default)]
pub struct ValidationProvider;

impl ValidationProvider {
    pub fn new() -> Self {
        Self
    }
}

impl Provider for ValidationProvider {
    fn name(&self) -> &'static str {
        "validation"
    }

    #[cfg(feature = "scaffold")]
    fn commands(&self) -> Vec<Box<dyn nakara_core::Command>> {
        crate::scaffold::commands()
    }
}
