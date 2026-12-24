//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=1
//@ diag: 11:39 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 13:74 note "in instantiation of function template specialization 'body<int>' requested here"
// A nested requirement that does not depend on a template parameter, decided
// in an instantiation: what its constant evaluation needs is instantiated
// before what its omitted default arguments use. Only the order of the errors
// shows it, so the first one ends the compilation (WP-5656).
template<class T> int late() { return T::nope; }
template<class T> int body() { return T::nope; }
constexpr bool f(bool b, int (*)() = &late<int>) { return b; }
template<class T> constexpr bool callee(bool b) { return b ? true : 0 == body<T>(); }
template<class T> bool g() {
    return requires(T t) { requires bool(f(true) & callee<int>(true)); t; };
}
bool u = g<int>();
