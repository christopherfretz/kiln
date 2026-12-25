// [basic.start.dynamic], [module.global.frag] (WP-5909): a named module
// whose variables only their default member initializers start is
// initialized, once, although neither it nor its importers use them.
//@ expect: run
//@ std: c++20
//@ module: unused_default_member_init=Inputs/unused-default-member-init.cppm
//@ module: unused_default_member_init_constant=Inputs/unused-default-member-init-constant.cppm
import unused_default_member_init;
import unused_default_member_init_constant;
int count[6];
int start(int i) { return ++count[i]; }
int main() {
  for (int c : count)
    if (c != 1)
      return 1;
  return 0;
}
