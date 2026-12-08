// [module.unit]/7, [temp.param]/10, Itanium C++ ABI §5.1.8 (WP-4925):
// closures created when a non-module consumer instantiates default template
// arguments of imported module templates keep the defining module's attachment
// (`W1m`) and number in its namespace stream, while `extern "C++"` templates
// remain attached to the global module.
//@ std: c++23
//@ module: m=Inputs/imported-template-default-lambda.cppm
//@ expect: run
//@ exit: 0
import m;

namespace N {
template <class T = decltype([] { return 2; })> struct B {
  int f() { return T{}(); }
};
} // namespace N

int main() {
  int sum = N::B<>{}.f() + N::C<>{}.f() + NGM::GM<>{}.f() + N::fn<>() +
            N::vt<> + N::LA_Def<>{}() + N::NTTP<>{}.f() + N::g();
  return sum == 44 ? 0 : 1;
}
