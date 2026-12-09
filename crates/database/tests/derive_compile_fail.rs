#[test]
fn model_relation_attributes_reject_invalid_shapes_and_keys() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/model_relation/*.rs");
}

#[test]
fn model_shape_attributes_reject_invalid_combinations() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/model_shape/*.rs");
}
