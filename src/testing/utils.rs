#[macro_export]
macro_rules! assert_pretty_snapshot {
    ($r:expr) => {
        let s = serde_yaml::to_string(&$r).unwrap();
        insta::assert_snapshot!(s);
    };
}
