// [temp.friend]/9, [temp.pre]/7: a friend function template with a constraint
// depending on an enclosing template parameter (including member variable
// templates, member function templates, and qualified static members of the
// enclosing class template) must be a definition; and an unqualified friend
// (function or function template) in a class template diagnoses a kind
// conflict against an enclosing-namespace class template at definition time (WP-3806); clang 22 no longer gives the [temp.friend]/9 errors.
//@ requires: clang<22
//@ expect: compile-fail
//@ strict-diags
//@ diag: 23:23 error "friend declaration with a constraint that depends on an enclosing template parameter must be a definition"
//@ diag: 24:23 error "friend declaration with a constraint that depends on an enclosing template parameter must be a definition"
//@ diag: 25:23 error "friend declaration with a constraint that depends on an enclosing template parameter must be a definition"
//@ diag: 36:34 error "redefinition of 'peek' as different kind of symbol"
//@ diag: 33:28 note "previous definition is here"
//@ diag: 37:16 error "redefinition of 'peek' as different kind of symbol"
//@ diag: 33:28 note "previous definition is here"

namespace N1 {
  template<class V> struct S {
    template<class U> static constexpr bool K = true;
    template<class U> static constexpr bool fn(U) { return true; }
    static constexpr bool B = true;
    template<class T> friend int bad1(const T&) requires K<T>;
    template<class T> friend int bad2(const T&) requires (fn(T{}));
    template<class T> friend int bad3(const T&) requires (S::B);
    // Negative controls: independent constraint or definition is valid.
    template<class T> friend int ok1(const T&) requires B;
    template<class T> friend int ok2(const T&) requires K<T> { return 0; }
  };
}

namespace N2 {
  template<class T> struct peek {};
  struct tag {};
  template<class V> struct S {
    template<class T> friend int peek(const T&);
    friend int peek(int);
    // Non-template tag does not conflict with function template (tag hiding).
    template<class T> friend int tag(const T&);
  };
  // Instantiating S must not duplicate the definition-time kind-conflict errors.
  S<int> inst;
}
