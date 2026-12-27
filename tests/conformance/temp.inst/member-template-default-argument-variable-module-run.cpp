// [temp.inst]/8 (WP-6464): the default arguments of a member template and of a
// generic lambda name `v<N>` only as a template argument, in a module interface:
// each is started once, called here or not.
//@ expect: run
//@ std: c++20
//@ module: default_argument_variable=Inputs/member-template-default-argument-variable.cppm
import default_argument_variable;
int main() {
  Member m;
  if (m.head<int>() + m.abbreviated(0) + lambda() + free_function(0) != 4) return 10;
  for (int i = 1; i <= 5; ++i)
    if (started[i] != 1) return i;
  return 0;
}
