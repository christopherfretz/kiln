// WP-4569: [temp.names], [temp.expl.spec] and [temp.spec.partial].
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 34:23 error "reference to 'S' is ambiguous"
//@ diag: 31:28 note "candidate found by name lookup is 'C1::S'"
//@ diag: 32:46 note "candidate found by name lookup is 'C1::I::S'"
//@ diag: 34:32 error "unknown type name 'UnknownType'"
//@ diag: 35:30 error "reference to 'S' is ambiguous"
//@ diag: 31:28 note "candidate found by name lookup is 'C1::S'"
//@ diag: 32:46 note "candidate found by name lookup is 'C1::I::S'"
//@ diag: 35:38 error "unknown type name 'UnknownType'"
//@ diag: 41:23 error "reference to 'S' is ambiguous"
//@ diag: 38:28 note "candidate found by name lookup is 'C3::S'"
//@ diag: 39:28 note "candidate found by name lookup is 'C3::I::S'"
//@ diag: 41:32 error "unknown type name 'UnknownType'"
//@ diag: 42:30 error "reference to 'S' is ambiguous"
//@ diag: 38:28 note "candidate found by name lookup is 'C3::S'"
//@ diag: 39:28 note "candidate found by name lookup is 'C3::I::S'"
//@ diag: 42:38 error "unknown type name 'UnknownType'"
//@ diag: 48:23 error "reference to 'S' is ambiguous"
//@ diag: 45:28 note "candidate found by name lookup is 'C4::S'"
//@ diag: 46:46 note "candidate found by name lookup is 'C4::I::S'"
//@ diag: 48:32 error "unknown type name 'UnknownType'"
//@ diag: 49:30 error "reference to 'S' is ambiguous"
//@ diag: 45:28 note "candidate found by name lookup is 'C4::S'"
//@ diag: 46:46 note "candidate found by name lookup is 'C4::I::S'"
//@ diag: 49:38 error "unknown type name 'UnknownType'"

namespace C1 {
  template<class T> struct S;
  inline namespace I { template<class T> int S; }
}
template<> struct C1::S<int> { UnknownType body; };
template<class T> struct C1::S<T*> { UnknownType body; };

namespace C3 {
  template<class T> struct S;
  inline namespace I { int S; }
}
template<> struct C3::S<int> { UnknownType body; };
template<class T> struct C3::S<T*> { UnknownType body; };

namespace C4 {
  template<class T> struct S;
  inline namespace I { template<class T> int S(T); }
}
template<> struct C4::S<int> { UnknownType body; };
template<class T> struct C4::S<T*> { UnknownType body; };

namespace Single { inline namespace I {
  template<class T> constexpr int vt = 0;
  template<class T> struct S;
} }
template<> constexpr int Single::vt<int> = 1;
template<class T> constexpr int Single::vt<T*> = 2;
template<> struct Single::S<int> { static constexpr int value = 3; };
template<class T> struct Single::S<T*> { static constexpr int value = 4; };
static_assert(Single::I::vt<int> == 1 && Single::I::vt<int*> == 2);
static_assert(Single::I::S<int>::value == 3 && Single::I::S<int*>::value == 4);
