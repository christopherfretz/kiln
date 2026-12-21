// [dcl.meaning.general]/3, [temp.expl.spec]/3, [temp.explicit]/3: explicit
// specialization and explicit instantiation do not match a function template
// brought into a namespace or class only by a using-declaration (WP-4597).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 24:22 error "no function template matches function template specialization 'h'"
//@ diag: 25:20 error "explicit instantiation of 'h' does not refer to a function template, variable template, member function, member class, or static data member"
//@ diag: 29:19 error "no function template matches function template specialization 'h'"
//@ diag: 30:17 error "explicit instantiation of 'h' does not refer to a function template, variable template, member function, member class, or static data member"
//@ diag: 37:26 error "no function template matches function template specialization 'h'"
//@ diag: 35:26 note "candidate template ignored: could not match 'void (int, int)' against 'void (int)'"
//@ diag: 38:24 error "explicit instantiation of 'h' does not refer to a function template, variable template, member function, member class, or static data member"
//@ diag: 35:26 note "candidate template ignored: could not match 'void (int, int)' against 'void (int)'"
//@ diag: 41:25 error "no function template matches function template specialization 'f'"
//@ diag: 42:23 error "explicit instantiation of 'f' does not refer to a function template, variable template, member function, member class, or static data member"
//@ diag: 46:27 error "no function template matches function template specialization 'm'"

namespace acme {
  template<class T> void h(T) {}
  void f(int) {}
}

namespace old { using ::acme::h; }
template<> void old::h<int>(int) {}
template void old::h<int>(int);

namespace old_unqual {
  using ::acme::h;
  template<> void h<int>(int) {}
  template void h<int>(int);
}

namespace old_mix {
  using ::acme::h;
  template<class T> void h(T, T) {}
}
template<> void old_mix::h<int>(int) {}
template void old_mix::h<int>(int);

namespace old_nt { using ::acme::f; }
template<> void old_nt::f(int) {}
template void old_nt::f(int);

struct BaseM { template<class T> void m(T); };
struct DerivedM : BaseM { using BaseM::m; };
template<> void DerivedM::m<int>(int) {}
