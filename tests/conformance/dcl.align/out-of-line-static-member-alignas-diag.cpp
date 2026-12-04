// [dcl.align]/2, /5, /6, [temp.inst]/4: validate substituted alignments
// in the static data member's instantiated definition.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:19 error "requested alignment is not a power of 2"
//@ diag: 16:29 note "in instantiation of static data member 'Invalid<int>::value' requested here"
//@ diag: 19:19 error "requested alignment is less than minimum alignment of 4 for type 'int'"
//@ diag: 20:26 note "in instantiation of static data member 'Under<char>::value' requested here"
//@ diag: 23:19 error "redeclaration has different alignment requirement (32 vs 16)"
//@ diag: 24:31 note "in instantiation of static data member 'Mismatch<int>::value' requested here"
//@ diag: 22:37 note "previous declaration is here"

template<class T> struct Invalid { static int value; };
template<class T> alignas(sizeof(T) - 1) int Invalid<T>::value;
int invalid = Invalid<int>::value;

template<class T> struct Under { static int value; };
template<class T> alignas(sizeof(T)) int Under<T>::value;
int under = Under<char>::value;

template<class T> struct Mismatch { alignas(sizeof(T) * 4) static int value; };
template<class T> alignas(sizeof(T) * 8) int Mismatch<T>::value;
int mismatch = Mismatch<int>::value;
