// [module.interface]/6: a function that a friend declaration in an exported
// class introduced can be exported later, also with a block-scope `extern`
// declaration of it in between, which binds no name in the namespace
// ([dcl.meaning]/3.5; WP-6408).
//@ expect: run
//@ std: c++20
//@ module: fbe=Inputs/friend-block-extern-export.cppm
import fbe;
int main() {
  E e;
  n::E o;
  return in(e, o) == 12 && (g)(e) == 1 && (n::g)(o) == 2 ? 0 : 1;
}
