// [expr.delete]/10, [basic.stc.dynamic.deallocation], [over.match.best],
// [temp.func.order], [class.dtor]/7.3 (P2719, WP-4853): equally specialized
// global type-aware `operator delete` / `operator delete[]` templates tie and
// are ambiguous (ill-formed), matching class-scope lookup, `operator new`, and
// `new`-cleanup diagnostics rather than silently picking first- or last-declared.
//@ verify
//@ oracle: none
//@ skip(clang): clang 22 silently picks the last-declared global type-aware operator delete template on a tie (while diagnosing class-scope ties, operator new ties, and global new-cleanup ties); [expr.delete]/10 and [temp.func.order] make equally specialized templates ambiguous
//@ args: -std=c++26 -ferror-limit=0 -Wno-ext-cxx-type-aware-allocators

namespace std {
  using size_t = __SIZE_TYPE__;
  enum class align_val_t : size_t {};
  template <class T> struct type_identity { using type = T; };
}

// Order A then B for single-object `operator delete`.
template <class T>
void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #d1
template <class T, class U = int>
void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #d2

// Order B then A for array `operator delete[]`.
template <class T, class U = int>
void operator delete[](std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #a1
template <class T>
void operator delete[](std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #a2

struct S { int x; };

struct WithVirtDtor {
  virtual ~WithVirtDtor() {}
  // expected-error@-1 {{multiple suitable 'operator delete' functions in the global namespace}}
  // expected-note@#d1 {{type aware 'operator delete' declared here in the global namespace}}
  // expected-note@#d2 {{type aware 'operator delete' declared here in the global namespace}}
};

struct WithDefaultVirtDtor { // expected-note 2 {{virtual destructor requires an unambiguous, accessible 'operator delete'}}
  virtual ~WithDefaultVirtDtor() = default;
  // expected-warning@-1 {{explicitly defaulted destructor is implicitly deleted}}
  // expected-note@-2 {{replace 'default' with 'delete'}}
  // expected-note@-3 {{explicitly defaulted function was implicitly deleted here}}
};

void use(S *p) {
  delete p;
  // expected-error@-1 {{multiple suitable 'operator delete' functions in the global namespace}}
  // expected-note@#d1 {{type aware 'operator delete' declared here in the global namespace}}
  // expected-note@#d2 {{type aware 'operator delete' declared here in the global namespace}}
  ::delete p;
  // expected-error@-1 {{multiple suitable 'operator delete' functions in the global namespace}}
  // expected-note@#d1 {{type aware 'operator delete' declared here in the global namespace}}
  // expected-note@#d2 {{type aware 'operator delete' declared here in the global namespace}}
  delete[] p;
  // expected-error@-1 {{multiple suitable 'operator delete[]' functions in the global namespace}}
  // expected-note@#a1 {{type aware 'operator delete[]' declared here in the global namespace}}
  // expected-note@#a2 {{type aware 'operator delete[]' declared here in the global namespace}}
  ::delete[] p;
  // expected-error@-1 {{multiple suitable 'operator delete[]' functions in the global namespace}}
  // expected-note@#a1 {{type aware 'operator delete[]' declared here in the global namespace}}
  // expected-note@#a2 {{type aware 'operator delete[]' declared here in the global namespace}}
  WithDefaultVirtDtor d; // expected-error {{attempt to use a deleted function}}
  (void)d;
}
