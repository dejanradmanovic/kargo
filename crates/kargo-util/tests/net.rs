//! The invocation-wide network switch, and the error it hands back instead of
//! a connection.
//!
//! Its own target because the switch is process-wide: a test that turned it on
//! inside another file would turn it on for whatever ran beside it.

use kargo_util::net;

#[test]
fn the_switch_is_off_until_an_invocation_sets_it() {
    assert!(!net::offline(), "a command that said nothing may use the network");

    net::set_offline(true);
    assert!(net::offline(), "--offline has to reach everything that downloads");

    net::set_offline(false);
    assert!(!net::offline(), "and the switch is not one-way");
}

#[test]
fn a_refusal_names_what_was_wanted_and_where_it_looked() {
    let err = net::refuse(
        "org.jetbrains.kotlin:kotlin-stdlib:2.3.0",
        "/home/dev/app/.kargo/dependencies",
    );
    let rendered = format!("{err:?}");

    assert!(
        rendered.contains("kotlin-stdlib:2.3.0"),
        "the coordinate is the whole question when the cache is short: {rendered}"
    );
    assert!(
        rendered.contains(".kargo/dependencies"),
        "and where to look for it: {rendered}"
    );
    assert!(
        !rendered.contains("connection") && !rendered.contains("proxy"),
        "nothing was attempted, so there is no connection to diagnose: {rendered}"
    );
}
