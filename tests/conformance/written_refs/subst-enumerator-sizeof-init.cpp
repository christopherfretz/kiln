//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-enumerator-sizeof-init.refs
// WP-5061 rule E1: a member enumerator whose value-dependent initializer
// (`_S_local_capacity = 15 / sizeof(_CharT)`) depends only on sizeof/alignof
// of template parameters with a fixed concrete layout is proved, together
// with every value-dependent sibling. Each `Use*` base clause reads one
// enumerator; its BaseClause key is complete (`unaccounted=0`) only where the
// rule proves the read, and every twin and hunt case still charges.

template <class T, unsigned long N> struct Probe { static const bool value = true; };

// Proved: sizeof of a builtin or a defined non-template class.
template <class T> struct Cap { enum { cap = 15 / sizeof(T) }; };
template <class T> struct UseCap : Probe<T, Cap<T>::cap> {};
UseCap<char> cap1;
UseCap<int> cap2;
struct Plain { int x[3]; };
UseCap<Plain> cap3;

// Proved: alignof, and an implicit enumerator counting from a pure one.
template <class T> struct Next { enum { a = alignof(T), b }; };
template <class T> struct UseNext : Probe<T, Next<T>::b> {};
UseNext<char> next1;
UseNext<double> next2;

// Proved, hunt: a class completed after an earlier specialization named it
// incompletely; a non-template class has one layout.
struct Late;
template <class T> struct Ptr { T *p; };
Ptr<Late> late_ptr;
struct Late { int x[5]; };
UseCap<Late> cap_late;

// Twin, charges: sizeof of a class template specialization (its completion
// is an instantiation), as the operand and as the argument.
template <class T> struct Box { T a[4]; };
template <class T> struct BoxCap { enum { cap = 15 / sizeof(Box<T>) }; };
template <class T> struct UseBoxCap : Probe<T, BoxCap<T>::cap> {};
UseBoxCap<char> box_cap1;
UseBoxCap<int> box_cap2;
UseCap<Box<int>> cap_box;

// Hunt, charges: an enumerator reading another enumerator.
template <class T> struct Chain { enum { a = sizeof(T), b = a * 2 }; };
template <class T> struct UseChain : Probe<T, Chain<T>::b> {};
UseChain<char> chain;

// Hunt, charges: a constexpr call.
template <class T> constexpr unsigned long sz() { return sizeof(T); }
template <class T> struct Call { enum { cap = sz<T>() }; };
template <class T> struct UseCall : Probe<T, Call<T>::cap> {};
UseCall<char> call;

// Hunt, charges: a pure enumerator whose sibling is not (the siblings fix
// the enumeration's underlying and promoted type).
template <class T> struct Sibling { enum { a = sizeof(T), big = sz<T>() }; };
template <class T> struct UseSibling : Probe<T, Sibling<T>::a> {};
UseSibling<char> sibling;

// Hunt, charges: a dependent fixed underlying type.
template <class T> struct Fixed { enum : T { cap = 15 / sizeof(T) }; };
template <class T> struct UseFixed : Probe<T, Fixed<T>::cap> {};
UseFixed<char> fixed;
