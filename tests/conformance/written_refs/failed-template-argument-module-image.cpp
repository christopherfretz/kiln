// WP-4588: a native image preserves accounting for the failing check.
//@ module: failed_head=Inputs/failed_template_argument_lookup.cppm
//@ two-step
//@ written-refs: failed-template-argument-module-image.refs
//@ args: -fkiln-written-ref-keys -fkiln-bmi-image
//@ std: c++20
import failed_head;
static_assert(result == sizeof(long));
