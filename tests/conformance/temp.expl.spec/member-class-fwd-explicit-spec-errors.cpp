// [temp.expl.spec]/5, /17: negative diagnostics for member class explicit
// specializations of a forward-declared member class:
// - missing member lookup in `O<int>::Regular`
// - missing `template<>` on explicit specialization of `O<int>::Regular::New<short>`
// - extraneous `template<> template<>` on `O<int>::Regular::New<short>` (Clang 22:
//   default-error `-Wextraneous-template-head` with note at `O<int>::Regular`).
// WP-4103.
//@ requires: clang>=22
//@ expect: compile-fail
//@ strict-diags
//@ diag: 23:1 error "extraneous template parameter list in template specialization"
//@ diag: 19:27 note "'template<>' header not required for explicitly-specialized class 'O<int>::Regular' declared here"
//@ diag: 25:25 error "template specialization requires 'template<>'"
//@ diag: 28:20 error "no type named 'Missing' in 'O<int>::Regular'"

template<class T> struct O {
  struct Regular;
};
template<> struct O<int>::Regular {
  template<class U> struct New {};
};

template<> template<> struct O<int>::Regular::New<short> {};

struct O<int>::Regular::New<long> {};

int main() {
  O<int>::Regular::Missing x{};
  (void)x;
}
