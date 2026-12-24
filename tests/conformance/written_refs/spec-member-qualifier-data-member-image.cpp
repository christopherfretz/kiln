// spec-member-qualifier-data-member.cpp with the templates in a module's declaration
// image (WP-6021).
//@ module: member_qualifier_data_member=Inputs/member_qualifier_data_member.cppm
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys -fkiln-bmi-image
//@ written-refs: spec-member-qualifier-data-member-image.refs
import member_qualifier_data_member;
template struct C<Has>;
template struct C<None>;
