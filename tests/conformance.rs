//! TS-1: the conformance kit on this plugin. Debug builds run Options::quick() (the Stop hook);
//! release builds run every rate and block size (the commit tester).

use openpreamp::OpenPreamp;
use openplugin::testing::{Options, conformance};

openplugin::testing::install_allocator!();

#[test]
fn conforms() {
    let options = if cfg!(debug_assertions) { Options::quick() } else { Options::default() };
    conformance(OpenPreamp::default, options).assert_pass();
}
