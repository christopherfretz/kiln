// [expr.delete]/10, [basic.stc.dynamic.deallocation], [over.match.best],
// [temp.func.order] (P2719, WP-4853): reversed declaration order, unrelated
// concepts, and partial-ordering ties among global type-aware `operator delete`
// / `operator delete[]` templates are all diagnosed as ambiguous (ill-formed).
//@ verify
//@ oracle: none
//@ skip(clang): clang 22 silently picks the last-declared global type-aware operator delete template on a tie (even for unrelated concepts and partial-ordering ties); [expr.delete]/10 and [temp.func.order] make equally specialized templates ambiguous
//@ args: -std=c++26 -ferror-limit=0 -Wno-ext-cxx-type-aware-allocators

namespace std {
  using size_t = __SIZE_TYPE__;
  enum class align_val_t : size_t {};
  template <class T> struct type_identity { using type = T; };
}

// Reversed order (B then A) for single-object `operator delete`.
template <class T, class U = int>
void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #d1
template <class T>
void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #d2

// Reversed order (A then B) for array `operator delete[]`.
template <class T>
void operator delete[](std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #a1
template <class T, class U = int>
void operator delete[](std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #a2

// Partial-ordering tie (`Pair<T, int>` vs `Pair<int, T>`), both more specialized
// than the unconstrained `T` templates above, but unordered with each other.
template <class A, class B> struct Pair { int x; };
template <class T>
void operator delete(std::type_identity<Pair<T, int>>, void *, std::size_t, std::align_val_t) noexcept; // #p1
template <class T>
void operator delete(std::type_identity<Pair<int, T>>, void *, std::size_t, std::align_val_t) noexcept; // #p2

// Unrelated-concepts tie (`C1` vs `C2`), both more constrained than unconstrained
// `T` templates above, but unordered with each other.
template <class T> struct Tagged { int x; };
template <class T> concept C1 = sizeof(T) >= 1;
template <class T> concept C2 = alignof(T) >= 1;
template <C1 T>
void operator delete(std::type_identity<Tagged<T>>, void *, std::size_t, std::align_val_t) noexcept; // #c1
template <C2 T>
void operator delete(std::type_identity<Tagged<T>>, void *, std::size_t, std::align_val_t) noexcept; // #c2

struct S { int x; };

void use(S *p, Pair<int, int> *pp, Tagged<int> *tp) {
  delete p;
  // expected-error@-1 {{multiple suitable 'operator delete' functions in the global namespace}}
  // expected-note@#d1 {{type aware 'operator delete' declared here in the global namespace}}
  // expected-note@#d2 {{type aware 'operator delete' declared here in the global namespace}}
  delete[] p;
  // expected-error@-1 {{multiple suitable 'operator delete[]' functions in the global namespace}}
  // expected-note@#a1 {{type aware 'operator delete[]' declared here in the global namespace}}
  // expected-note@#a2 {{type aware 'operator delete[]' declared here in the global namespace}}
  delete pp;
  // expected-error@-1 {{multiple suitable 'operator delete' functions in the global namespace}}
  // expected-note@#p1 {{type aware 'operator delete' declared here in the global namespace}}
  // expected-note@#p2 {{type aware 'operator delete' declared here in the global namespace}}
  delete tp;
  // expected-error@-1 {{multiple suitable 'operator delete' functions in the global namespace}}
  // expected-note@#c1 {{type aware 'operator delete' declared here in the global namespace}}
  // expected-note@#c2 {{type aware 'operator delete' declared here in the global namespace}}
}
