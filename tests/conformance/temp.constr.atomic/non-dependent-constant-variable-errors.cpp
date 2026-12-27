// [temp.inst]/8, [expr.const]: a variable that is usable in constant expressions
// (constexpr, a const integral one, a reference) and that a non-dependent atom
// names is needed for constant evaluation when the satisfaction is decided,
// reached or not. clang 19 and 22 agree; GCC 13, 14 and 16.1 accept every
// line (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ diag: 50:39 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 69:46 note "in instantiation of variable template specialization 'c1<int>' requested here"
//@ diag: 70:15 note "while checking the satisfaction of concept 'V1<int>' requested here"
//@ diag: 51:35 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 71:46 note "in instantiation of variable template specialization 'c2<int>' requested here"
//@ diag: 72:15 note "while checking the satisfaction of concept 'V2<int>' requested here"
//@ diag: 52:45 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 73:46 note "in instantiation of variable template specialization 'c3<int>' requested here"
//@ diag: 74:15 note "while checking the satisfaction of concept 'V3<int>' requested here"
//@ diag: 53:30 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 75:46 note "in instantiation of variable template specialization 'c4<int>' requested here"
//@ diag: 76:15 note "while checking the satisfaction of concept 'V4<int>' requested here"
//@ diag: 54:36 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 77:46 note "in instantiation of variable template specialization 'c5<int>' requested here"
//@ diag: 78:15 note "while checking the satisfaction of concept 'V5<int>' requested here"
//@ diag: 55:31 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 79:46 note "in instantiation of variable template specialization 'c6<int>' requested here"
//@ diag: 80:15 note "while checking the satisfaction of concept 'V6<int>' requested here"
//@ diag: 56:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 81:46 note "in instantiation of template class 'M1<int>' requested here"
//@ diag: 58:41 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 83:55 note "in instantiation of static data member 'M2<int>::m' requested here"
//@ diag: 84:15 note "while checking the satisfaction of concept 'S2<int>' requested here"
//@ diag: 59:57 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 85:55 note "in instantiation of static data member 'M3<int>::m' requested here"
//@ diag: 86:15 note "while checking the satisfaction of concept 'S3<int>' requested here"
//@ diag: 60:60 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 87:55 note "in instantiation of static data member 'M4<int>::m' requested here"
//@ diag: 88:15 note "while checking the satisfaction of concept 'S4<int>' requested here"
//@ diag: 62:36 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 89:55 note "in instantiation of static data member 'M5<int>::m' requested here"
//@ diag: 90:15 note "while checking the satisfaction of concept 'S5<int>' requested here"
//@ diag: 64:42 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 91:55 note "in instantiation of static data member 'M6<int>::m' requested here"
//@ diag: 92:15 note "while checking the satisfaction of concept 'S6<int>' requested here"
//@ diag: 65:55 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 93:55 note "in instantiation of static data member 'M7<int>::m' requested here"
//@ diag: 94:15 note "while checking the satisfaction of concept 'S7<int>' requested here"
//@ diag: 67:51 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 95:55 note "in instantiation of static data member 'M8<int>::m' requested here"
//@ diag: 96:15 note "while checking the satisfaction of concept 'S8<int>' requested here"
template <class T> constexpr int c1 = T::none;
template <class T> const int c2 = T::none;
template <class T> constinit const int c3 = T::none;
template <class T> int &c4 = T::none;
template <class T> const int &c5 = T::none;
template <class T> int &&c6 = T::none;
template <class T> struct M1 { static const int m = T::none; };
template <class T> struct M2 { static const int m; };
template <class T> const int M2<T>::m = T::none;
template <class T> struct M3 { static constexpr int m = T::none; };
template <class T> struct M4 { static inline const int m = T::none; };
template <class T> struct M5 { static int &m; };
template <class T> int &M5<T>::m = T::none;
template <class T> struct M6 { static const int &m; };
template <class T> const int &M6<T>::m = T::none;
template <class T> struct M7 { static inline int &m = T::none; };
template <class T> struct M8 { static constinit const int m; };
template <class T> constinit const int M8<T>::m = T::none;

template <class T> concept V1 = bool(true || c1<int> == 1);
static_assert(V1<int>);
template <class T> concept V2 = bool(true || c2<int> == 1);
static_assert(V2<int>);
template <class T> concept V3 = bool(true || c3<int> == 1);
static_assert(V3<int>);
template <class T> concept V4 = bool(true || c4<int> == 1);
static_assert(V4<int>);
template <class T> concept V5 = bool(true || c5<int> == 1);
static_assert(V5<int>);
template <class T> concept V6 = bool(true || c6<int> == 1);
static_assert(V6<int>);
template <class T> concept S1 = bool(true || M1<int>::m == 1);
static_assert(S1<int>);
template <class T> concept S2 = bool(true || M2<int>::m == 1);
static_assert(S2<int>);
template <class T> concept S3 = bool(true || M3<int>::m == 1);
static_assert(S3<int>);
template <class T> concept S4 = bool(true || M4<int>::m == 1);
static_assert(S4<int>);
template <class T> concept S5 = bool(true || M5<int>::m == 1);
static_assert(S5<int>);
template <class T> concept S6 = bool(true || M6<int>::m == 1);
static_assert(S6<int>);
template <class T> concept S7 = bool(true || M7<int>::m == 1);
static_assert(S7<int>);
template <class T> concept S8 = bool(true || M8<int>::m == 1);
static_assert(S8<int>);
