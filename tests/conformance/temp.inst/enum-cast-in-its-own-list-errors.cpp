// [dcl.enum]/6: the errors of `enum-cast-in-its-own-list.cpp` outside
// SFINAE. Not strict: clang adds a note "definition of 'M' is not complete
// until the closing '}'" that kiln does not give. WP-5944.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 15:52 error "'M' is an incomplete type"
//@ diag: 17:56 error "'M' is an incomplete type"
//@ diag: 19:56 error "'M' is an incomplete type"
//@ diag: 21:55 error "invalid use of incomplete type 'M'"
//@ diag: 23:55 error "invalid use of incomplete type 'M'"
//@ diag: 25:54 error "with incomplete return type 'Call<int>::M'"
//@ diag: 27:63 error "_Atomic cannot be applied to incomplete type 'M'"
//@ diag: 29:54 error "'M' is an incomplete type"
template <class M> M make();
template <class T> struct Fn { enum M { X = 1, Y = M(0) }; };
template struct Fn<int>;
template <class T> struct Static { enum M { X = 1, Y = static_cast<M>(1) }; };
template struct Static<int>;
template <class T> struct CStyle { enum M { X = 1, Y = (M)1 }; };
template struct CStyle<int>;
template <class T> struct Value { enum M { X = 1, Y = M() }; };
template struct Value<int>;
template <class T> struct Brace { enum M { X = 1, Y = M{} }; };
template struct Brace<int>;
template <class T> struct Call { enum M { X = 1, Y = make<M>() }; };
template struct Call<int>;
template <class T> struct Atomic { enum M { X = 1, Y = sizeof(_Atomic(M) *) }; };
template struct Atomic<int>;
template <class T> int block() { enum M { X = 1, Y = M(0) }; return 0; }
template int block<int>();
