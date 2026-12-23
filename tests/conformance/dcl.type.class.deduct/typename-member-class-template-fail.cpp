// [dcl.type.class.deduct]/1, /2: `typename M<O>::G` naming a class template
// (or an alias template) is an error where no class type is deduced.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 30:9 error "no matching function for call to 'param'"
//@ diag: 32:10 error "no matching function for call to 'result'"
//@ diag: 33:60 error "typename specifier refers to class template member in 'M<Y>'; argument deduction not allowed here"
//@ diag: 35:64 error "typename specifier refers to class template member in 'M<Y>'; argument deduction not allowed here"
//@ diag: 52:9 error "no matching function for call to 'constant'"
//@ diag: 53:44 error "typename specifier refers to class template member in 'M<Y>'; argument deduction not allowed here"
//@ diag: 55:67 error "declaration of variable 'x'"
//@ diag: 58:9 error "no matching function for call to 'alias_param'"
//@ diag: 37:62 error "typename specifier refers to class template member in 'M<Y>'; argument deduction not allowed here"
//@ diag: 39:59 error "typename specifier refers to class template member in 'M<Y>'; argument deduction not allowed here"
//@ diag: 41:63 error "typename specifier refers to class template member in 'M<Y>'; argument deduction not allowed here"
//@ diag: 43:75 error "typename specifier refers to class template member in 'M<Y>'; argument deduction not allowed here"
//@ diag: 45:51 error "typename specifier refers to class template member in 'M<Y>'; argument deduction not allowed here"
//@ diag: 47:71 error "typename specifier refers to class template member in 'M<Y>'; argument deduction not allowed here"
//@ diag: 49:62 error "typename specifier refers to class template member in 'M<Y>'; argument deduction not allowed here"
//@ diag: 59:68 error "typename specifier refers to alias template member in 'M<Y>'; argument deduction not allowed here"
struct Y {};
struct Z {};
template <class O> struct M {
  template <class T> struct G { T t; O o; G(T a, O b) : t(a), o(b) {} };
  template <class T> using A = G<T>;
};
template <class> struct Any { static constexpr int v = 0; };

template <class O, class T> int param(typename M<O>::G x) { return 0; }
int a = param<Y, Z>(M<Y>::G<Z>(Z{}, Y{}));
template <class O, class T> typename M<O>::G result() { return M<Y>::G<Z>(Z{}, Y{}); }
int b = (result<Y, Z>(), 0);
template <class O, class T> struct Member { typename M<O>::G x; };
Member<Y, Z> *c1; int c = sizeof(Member<Y, Z>);
template <class O, class T> struct MemberInit { typename M<O>::G x{T{}, O{}}; };
int d = sizeof(MemberInit<Y, Z>);
template <class O> int size() { return sizeof(typename M<O>::G); }
int e = size<Y>();
template <class O> int named() { using X = typename M<O>::G; return 0; }
int f = named<Y>();
template <class O> int argument() { return Any<typename M<O>::G>::v; }
int g = argument<Y>();
template <class O, class T> int cast() { (void)static_cast<typename M<O>::G>(T{}); return 0; }
int h = cast<Y, Z>();
template <class O> int pointer() { typename M<O>::G *p = nullptr; return 0; }
int i = pointer<Y>();
template <class O, class T> int lambda() { auto l = [](typename M<O>::G x) {}; return 0; }
int j = lambda<Y, Z>();
template <class O, class T> int array() { new typename M<O>::G *(nullptr); return 0; }
int k = array<Y, Z>();
template <class O, typename M<O>::G V> int constant() { return 0; }
int l = constant<Y, M<Y>::G<Z>(Z{}, Y{})>();
template <class O, class T> typename M<O>::G variable{T{}, O{}};
int m = (variable<Y, Z>, 0);
template <class O> struct NoInit { static inline typename M<O>::G x; };
int n = sizeof(NoInit<Y>);
template <class O, class T> int alias_param(typename M<O>::A x) { return 0; }
int o = alias_param<Y, Z>(M<Y>::G<Z>(Z{}, Y{}));
template <class O> int alias_size() { return sizeof(typename M<O>::A); }
int p = alias_size<Y>();
