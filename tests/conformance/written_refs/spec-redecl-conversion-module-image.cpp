// An out-of-line conversion function definition's own target, written
// through other sugar than its in-class declaration's (spec/ast.md
// §18.9.1, spec/modules.md, WP-3919), is carried in the unit's
// declaration image (`conv_written`), so the importer's instantiation
// gets the definition's row keyed by the member.
//@ module: conv_sugar_mod=Inputs/conv_sugar_mod.cppm
//@ two-step
//@ written-refs: spec-redecl-conversion-module-image.refs
//@ args: -fkiln-written-refs -fkiln-bmi-image
//@ std: c++20
import conv_sugar_mod;
void use() { cn::C<cn::A> c; cn::A::Y y = c; (void)y; }
