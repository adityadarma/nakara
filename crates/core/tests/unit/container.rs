// Compiled as a child module to retain access to crate-private details.
use super::*;

#[derive(Debug, PartialEq)]
struct Greeting(&'static str);

#[test]
fn binds_and_resolves_by_type() {
    let mut container = Container::new();
    container.bind(Greeting("halo"));
    assert_eq!(*container.resolve::<Greeting>().unwrap(), Greeting("halo"));
    assert!(container.resolve::<String>().is_err());
}

#[test]
fn named_instances_sit_beside_the_unnamed_one() {
    let mut container = Container::new();
    container
        .bind(Greeting("default"))
        .bind_named("formal", Greeting("selamat pagi"))
        .bind_named("casual", Greeting("halo"));
    assert_eq!(
        *container.resolve::<Greeting>().unwrap(),
        Greeting("default")
    );
    assert_eq!(
        *container.resolve_named::<Greeting>("formal").unwrap(),
        Greeting("selamat pagi")
    );
    assert!(container.get_named::<Greeting>("missing").is_none());
    assert!(
        container.get_named::<String>("formal").is_none(),
        "keyed by type too"
    );
    let error = container.resolve_named::<Greeting>("missing").unwrap_err();
    assert!(matches!(
        error,
        NamedResourceError::NotDefined { ref name, .. } if name == "missing"
    ));

    let mut other = Container::new();
    other.bind_named("casual", Greeting("hai"));
    container.extend(&other);
    assert_eq!(
        *container.resolve_named::<Greeting>("casual").unwrap(),
        Greeting("hai")
    );
}
