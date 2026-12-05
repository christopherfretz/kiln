// WP-4588: replay recomputes the failed check's lookup accounting.
//@ module: failed_head=Inputs/failed_template_argument_lookup.cppm
// The image test uses a two-step build.
//@ written-refs: failed-template-argument-module-replay.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
import failed_head;
static_assert(result == sizeof(long));
