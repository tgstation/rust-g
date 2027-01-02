const VALID_JSON_MAX_RECURSION_DEPTH: usize = 8;

byond_fn!(fn json_is_valid(text) {
    Some(
        if json_threat_protection::from_str(text)
            .with_max_depth(VALID_JSON_MAX_RECURSION_DEPTH)
            .validate()
            .is_ok()
        {
            "true"
        } else {
            "false"
        },
    )
});
