// [basic.def.odr], [over.match.funcs], [expr.new], [basic.stc.dynamic.allocation]:
// deduplicating redeclarations of one allocation/deallocation function template
// must keep distinct templates (different parameter signatures or differing
// only in constraints) as distinct candidates so real ambiguities still
// diagnose (WP-4813).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 46:30 error "call to 'operator new' is ambiguous"
//@ diag: 47:35 error "call to 'operator new' is ambiguous"
//@ diag: 48:36 error "call to 'operator new' is ambiguous"
//@ diag: 49:35 warning "multiple suitable 'operator delete' functions for 'Throwing'; no 'operator delete' function will be invoked if initialization throws an exception"
using size_t = decltype(sizeof(0));

// Distinct global templates with different parameter lists, each redeclared.
struct SigAmbig {};
template <class T> void* operator new(size_t n, SigAmbig, T, int);
template <class T> void* operator new(size_t n, SigAmbig, T, int) { return ::operator new(n); }
template <class T> void* operator new(size_t n, SigAmbig, int, T);
template <class T> void* operator new(size_t n, SigAmbig, int, T) { return ::operator new(n); }

// Distinct global templates differing only in constraints, each redeclared.
struct ConAmbig {};
template <class T> requires (sizeof(T) >= 1) void* operator new(size_t n, ConAmbig, T);
template <class T> requires (sizeof(T) >= 1) void* operator new(size_t n, ConAmbig, T) { return ::operator new(n); }
template <class T> requires (sizeof(T) <= 8) void* operator new(size_t n, ConAmbig, T);
template <class T> requires (sizeof(T) <= 8) void* operator new(size_t n, ConAmbig, T) { return ::operator new(n); }

// Distinct class-member templates, each declared in-class and defined out-of-line.
struct ClassAmbig {
  template <class T> static void* operator new(size_t n, T, int);
  template <class T> static void* operator new(size_t n, int, T);
};
template <class T> void* ClassAmbig::operator new(size_t n, T, int) { return ::operator new(n); }
template <class T> void* ClassAmbig::operator new(size_t n, int, T) { return ::operator new(n); }

// Two distinct matching placement operator delete templates (differing in
// constraints, both satisfied for int), each redeclared.
struct DelAmbig {};
template <class T> void* operator new(size_t n, DelAmbig, T) { return ::operator new(n); }
template <class T> requires (sizeof(T) >= 1) void operator delete(void* p, DelAmbig, T);
template <class T> requires (sizeof(T) >= 1) void operator delete(void* p, DelAmbig, T) { ::operator delete(p); }
template <class T> requires (sizeof(T) <= 8) void operator delete(void* p, DelAmbig, T);
template <class T> requires (sizeof(T) <= 8) void operator delete(void* p, DelAmbig, T) { ::operator delete(p); }
struct Throwing { Throwing() { throw 1; } };

int* ambig_global() { return new (SigAmbig{}, 1, 2) int; }
int* ambig_constrained() { return new (ConAmbig{}, 1) int; }
ClassAmbig* ambig_class() { return new (1, 2) ClassAmbig; }
Throwing* ambig_delete() { return new (DelAmbig{}, 1) Throwing; }
