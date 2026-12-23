//@ expect: run
//@ std: c++20
//@ min-oracle: 22
//@ module: variable_definition=Inputs/variable-definition.cppm
// WP-5656: as variable-definition-pch-run.cpp, for a module interface. clang 19
// rejects the out-of-class definitions of the global module fragment.
import variable_definition;
int main() {
  bool ok = plain() && argument() && shared<int>() && shared<long>() && C().captures(7) && same(typeid(vr<1>), typeid(Q));
  for (int i = 1; i <= 7; ++i) if (runs[i] != 1) return i;
  return ok && runs[9] == 0 ? 0 : 100;
}
