// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::env;

#[test]
fn converts_values_options_and_env_readers() {
    assert_eq!(Setting::from(12_u32).resolve(10), Ok(12));
    assert_eq!(Setting::<u32>::from(None).resolve(10), Ok(10));
    assert_eq!(Setting::<u32>::default(), Setting::Unset);
    assert_eq!(
        Setting::<String>::from("bcrypt").get(),
        Ok(Some(&"bcrypt".to_owned()))
    );

    let missing = "NAKARA_SETTING_TEST_SURELY_UNSET_VARIABLE";
    assert_eq!(Setting::<u32>::from(env::parse(missing)), Setting::Unset);
    assert_eq!(
        Setting::<String>::from(env::string(missing)),
        Setting::Unset
    );

    assert_eq!(
        Setting::<String>::from(env::string(missing).default("api")).resolve("x".into()),
        Ok("api".into())
    );
    assert_eq!(Setting::from(3_u64).map(|s| s * 1000), Setting::Value(3000));
    assert_eq!(
        Setting::<u32>::Unset.required("port").unwrap_err(),
        "port is required"
    );
    let error: Result<Option<u32>, EnvError> = Err(EnvError::invalid("HASH_COST", "is invalid"));
    let invalid = Setting::from(error);
    assert_eq!(
        invalid.resolve(10).unwrap_err().to_string(),
        "HASH_COST is invalid"
    );
}
