//@ expect: compile-pass
//@ std: c++20
//@ args: -Wno-potentially-evaluated-expression
// WP-5656: no `typeid` here is evaluated, or its constraint is not checked:
// nothing it names is instantiated.
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); };
struct N { int m; };
template<class T> P &vr = T::nope;
template<class T> P vo = T::nope;
template<class T> N &nr = T::nope;
template<class T> N no = T::nope;
int s1 = sizeof(int(true || &typeid(vr<int>)));
int s2 = sizeof(int(true || &typeid(vo<int>)));
int s3 = sizeof(int[sizeof(int(true || &typeid(vr<int>)))]);
int s4 = sizeof(int{(true || &typeid(vr<int>))});
decltype(static_cast<int (*)[(true || &typeid(nr<int>))]>(nullptr)) p5;
decltype(static_cast<int (*)[(true || &typeid(no<int>))]>(nullptr)) p6;
static_assert(requires { (true || &typeid(vr<int>)); });
template<class U> requires (true || &typeid(vr<int>) != nullptr) void h(U);
template<class U> concept C = (true || &typeid(vo<int>) != nullptr);
