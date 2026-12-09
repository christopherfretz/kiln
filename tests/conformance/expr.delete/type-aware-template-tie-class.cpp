// [expr.delete]/10, [basic.stc.dynamic.deallocation], [over.match.best],
// [temp.func.order], [expr.new]/19-20 (P2719, WP-4853): class-scope ties
// between equally specialized type-aware `operator delete` / `operator delete[]`
// templates (in both declaration orders, unrelated concepts, virtual
// destructors), two-base lookup ambiguity (single diagnostic), untyped
// constrained class `operator delete` ties, and non-template `operator new`
// exact-match ties are diagnosed as ambiguous, matching clang 22.
//@ verify
//@ requires: clang>=22
//@ args: -std=c++26 -ferror-limit=0 -Wno-ext-cxx-type-aware-allocators -Wno-new-returns-null

namespace std {
  using size_t = __SIZE_TYPE__;
  enum class align_val_t : size_t {};
  template <class T> struct type_identity { using type = T; };
}

template <class T> concept C1 = sizeof(T) >= 1;
template <class T> concept C2 = alignof(T) >= 1;

struct ClassTieAB {
  int x;
  template <class T> void *operator new(std::type_identity<T>, std::size_t, std::align_val_t);
  template <class T> void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #ab1
  template <class T, class U = int> void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #ab2
  template <class T> void *operator new[](std::type_identity<T>, std::size_t, std::align_val_t);
  template <class T> void operator delete[](std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #aba1
  template <class T, class U = int> void operator delete[](std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #aba2
};

struct ClassTieBA {
  int x;
  template <class T> void *operator new(std::type_identity<T>, std::size_t, std::align_val_t);
  template <class T, class U = int> void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #ba1
  template <class T> void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #ba2
  template <class T> void *operator new[](std::type_identity<T>, std::size_t, std::align_val_t);
  template <class T, class U = int> void operator delete[](std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #baa1
  template <class T> void operator delete[](std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #baa2
};

struct ClassVirtTie {
  virtual ~ClassVirtTie() {}
  // expected-error@-1 {{multiple suitable 'operator delete' functions in 'ClassVirtTie'}}
  // expected-note@#v1 {{member 'operator delete' declared here}}
  // expected-note@#v2 {{member 'operator delete' declared here}}
  template <class T> void *operator new(std::type_identity<T>, std::size_t, std::align_val_t);
  template <class T> void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #v1
  template <class T, class U = int> void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #v2
};

struct ClassConceptTie {
  template <class T> void *operator new(std::type_identity<T>, std::size_t, std::align_val_t);
  template <C1 T> void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #cc1
  template <C2 T> void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #cc2
};

struct B1 {
  template <class T> void *operator new(std::type_identity<T>, std::size_t, std::align_val_t);
  template <class T> void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #b1
};
struct B2 {
  template <class T> void *operator new(std::type_identity<T>, std::size_t, std::align_val_t);
  template <class T> void operator delete(std::type_identity<T>, void *, std::size_t, std::align_val_t) noexcept; // #b2
};
struct TwoBases : B1, B2 {};

template <class T> struct UntypedConstrainedDel {
  void operator delete(void *) noexcept requires C1<T>; // #uc1
  void operator delete(void *) noexcept requires C2<T>; // #uc2
};

struct NonTmplNewDefaultTie {
  static void *operator new(std::size_t); // #nd1
  static void *operator new(std::size_t, int = 0); // #nd2
};

template <class T> struct NonTmplNewConstrainedTie {
  static void *operator new(std::size_t) requires C1<T>; // #nc1
  static void *operator new(std::size_t) requires C2<T>; // #nc2
};

void test(ClassTieAB *ab, ClassTieBA *ba, ClassConceptTie *cc, TwoBases *tb, UntypedConstrainedDel<int> *uc) {
  delete ab;
  // expected-error@-1 {{multiple suitable 'operator delete' functions in 'ClassTieAB'}}
  // expected-note@#ab1 {{member 'operator delete' declared here}}
  // expected-note@#ab2 {{member 'operator delete' declared here}}
  delete[] ab;
  // expected-error@-1 {{multiple suitable 'operator delete[]' functions in 'ClassTieAB'}}
  // expected-note@#aba1 {{member 'operator delete[]' declared here}}
  // expected-note@#aba2 {{member 'operator delete[]' declared here}}
  delete ba;
  // expected-error@-1 {{multiple suitable 'operator delete' functions in 'ClassTieBA'}}
  // expected-note@#ba1 {{member 'operator delete' declared here}}
  // expected-note@#ba2 {{member 'operator delete' declared here}}
  delete[] ba;
  // expected-error@-1 {{multiple suitable 'operator delete[]' functions in 'ClassTieBA'}}
  // expected-note@#baa1 {{member 'operator delete[]' declared here}}
  // expected-note@#baa2 {{member 'operator delete[]' declared here}}
  delete cc;
  // expected-error@-1 {{multiple suitable 'operator delete' functions in 'ClassConceptTie'}}
  // expected-note@#cc1 {{member 'operator delete' declared here}}
  // expected-note@#cc2 {{member 'operator delete' declared here}}
  delete tb;
  // expected-error@-1 {{member 'operator delete' found in multiple base classes of different types}}
  // expected-note@#b1 {{member found by ambiguous name lookup}}
  // expected-note@#b2 {{member found by ambiguous name lookup}}
  delete uc;
  // expected-error@-1 {{multiple suitable 'operator delete' functions in 'UntypedConstrainedDel<int>'}}
  // expected-note@#uc1 {{member 'operator delete' declared here}}
  // expected-note@#uc2 {{member 'operator delete' declared here}}
  (void)new NonTmplNewDefaultTie;
  // expected-error@-1 {{call to 'operator new' is ambiguous}}
  // expected-note@#nd1 {{candidate function}}
  // expected-note@#nd2 {{candidate function}}
  (void)new NonTmplNewConstrainedTie<int>;
  // expected-error@-1 {{call to 'operator new' is ambiguous}}
  // expected-note@#nc1 {{candidate function}}
  // expected-note@#nc2 {{candidate function}}
}
