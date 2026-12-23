//@ expect: compile-fail
//@ std: c++20
//@ args: -Wno-potentially-evaluated-expression -Wno-unused-value
//@ strict-diags
//@ diag: 28:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 31:47 note "in instantiation of variable template specialization 'vr<int, 1>' requested here"
//@ diag: 28:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 32:57 note "in instantiation of variable template specialization 'vr<int, 2>' requested here"
//@ diag: 28:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 33:38 note "in instantiation of variable template specialization 'vr<int, 3>' requested here"
//@ diag: 28:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 34:45 note "in instantiation of variable template specialization 'vr<int, 4>' requested here"
//@ diag: 28:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 35:38 note "in instantiation of variable template specialization 'vr<int, 5>' requested here"
//@ diag: 28:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 36:36 note "in instantiation of variable template specialization 'vr<int, 6>' requested here"
//@ diag: 28:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 38:58 note "in instantiation of variable template specialization 'vr<int, 8>' requested here"
//@ diag: 30:32 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 39:55 note "in instantiation of static data member 'A<int>::r' requested here"
//@ diag: 28:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 41:51 note "in instantiation of variable template specialization 'vr<int, 10>' requested here"
// WP-5656: a constant-expression nested in an unevaluated operand is not part
// of that operand: a `typeid` there is evaluated and instantiates what it names.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); };
template<int N> struct Y {};
template<class T, int N> P &vr = T::nope;
template<class T> struct A { static P &r; };
template<class T> P &A<T>::r = T::nope;
decltype(static_cast<int (*)[(true || &typeid(vr<int, 1>))]>(nullptr)) p1;
bool b2 = noexcept(static_cast<int (*)[(true || &typeid(vr<int, 2>))]>(nullptr));
int s3 = sizeof(int[(true || &typeid(vr<int, 3>))]);
int s4 = sizeof([](int (*)[(true || &typeid(vr<int, 4>))]) {});
decltype(new int[2][(true || &typeid(vr<int, 5>))]) p5;
int s6 = sizeof(Y<(true || &typeid(vr<int, 6>))>);
static_assert(requires { requires (true || &typeid(vr<int, 7>) != nullptr); });
decltype(static_cast<void (*)() noexcept(true || &typeid(vr<int, 8>))>(nullptr)) p8;
decltype(static_cast<int (*)[(true || &typeid(A<int>::r))]>(nullptr)) p9;
template<class U> void f() {
    decltype(static_cast<int (*)[(true || &typeid(vr<int, 10>))]>(nullptr)) q;
}
