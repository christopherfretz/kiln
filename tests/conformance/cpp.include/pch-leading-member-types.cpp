// WP-4212: compare the PCH consumer's written references against the
// textual consumer's golden, including the header's rebuilt pattern rows.
//@ written-refs: pch-leading-member-types.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
//@ pch: Inputs/leading_member_types.h
struct Input { static constexpr int value = 1; };
int run() {
  Derived<Input> instance;
  return instance.get() + instance.make().value + instance.value + instance.expression();
}
void use_relinked() {
  Relink<Input>::by_alias();
  Relink<Input>::by_member();
}
