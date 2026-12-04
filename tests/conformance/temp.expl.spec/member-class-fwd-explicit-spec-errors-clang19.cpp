// [temp.expl.spec]/5, /17: Clang 19 shape of
// member-class-fwd-explicit-spec-errors.cpp (extraneous `template<>` before a
// member template of an explicitly specialized member class is a plain warning
// in Clang 19). WP-4103.
//@ requires: clang<22
//@ expect: compile-fail
//@ strict-diags
//@ diag: 20:1 warning "extraneous template parameter list in template specialization"
//@ diag: 16:27 note "'template<>' header not required for explicitly-specialized class 'O<int>::Regular' declared here"
//@ diag: 22:25 error "template specialization requires 'template<>'"
//@ diag: 25:20 error "no type named 'Missing' in 'O<int>::Regular'"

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
