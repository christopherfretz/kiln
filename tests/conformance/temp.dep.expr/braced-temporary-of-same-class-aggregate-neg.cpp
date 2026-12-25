// [dcl.init.general]/16.6, [expr.type.conv]/2: `Y{y}` is a prvalue of the
// class `Y`; in a template it does not copy-initialize an object of an
// unrelated aggregate `Z`, although the bare list `{y}` does (`ok`).
// WP-5987: at -fclang-compat=19 the six uses below were accepted. Matches
// clang 19 and 22.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 37:28 error "no viable conversion from 'Y' to 'typename IdS<int, Z>::type' (aka 'Z')"
//@ diag: 50:3 note "in instantiation of function template specialization 'var<int>' requested here"
//@ diag: 32:8 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'Y' to 'const Z &' for 1st argument"
//@ diag: 32:8 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'Y' to 'Z &&' for 1st argument"
//@ diag: 38:28 error "no viable conversion from 'Y' to 'typename IdS<int, Z>::type' (aka 'Z')"
//@ diag: 32:8 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'Y' to 'const Z &' for 1st argument"
//@ diag: 32:8 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'Y' to 'Z &&' for 1st argument"
//@ diag: 39:28 error "no viable conversion from 'Y' to 'typename IdS<int, Z>::type' (aka 'Z')"
//@ diag: 32:8 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'Y' to 'const Z &' for 1st argument"
//@ diag: 32:8 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'Y' to 'Z &&' for 1st argument"
//@ diag: 41:69 error "no viable conversion from returned value of type 'Y' to function return type 'typename IdS<int, Z>::type' (aka 'Z')"
//@ diag: 51:3 note "in instantiation of function template specialization 'ret1<int>' requested here"
//@ diag: 32:8 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'Y' to 'const Z &' for 1st argument"
//@ diag: 32:8 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'Y' to 'Z &&' for 1st argument"
//@ diag: 42:69 error "no viable conversion from returned value of type 'Y' to function return type 'typename IdS<int, Z>::type' (aka 'Z')"
//@ diag: 52:3 note "in instantiation of function template specialization 'ret2<int>' requested here"
//@ diag: 32:8 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'Y' to 'const Z &' for 1st argument"
//@ diag: 32:8 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'Y' to 'Z &&' for 1st argument"
//@ diag: 43:70 error "no viable conversion from returned value of type 'Y' to function return type 'typename IdS<int, Z>::type' (aka 'Z')"
//@ diag: 53:3 note "in instantiation of function template specialization 'ret3<int>' requested here"
//@ diag: 32:8 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'Y' to 'const Z &' for 1st argument"
//@ diag: 32:8 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'Y' to 'Z &&' for 1st argument"
struct Y { Y() = default; Y(int) {} };
struct Dv : Y {};
struct Z { Y y; };
template <class A, class B> struct IdS { using type = B; };
template <class T> void var(T) {
  Y y{};
  Dv d{};
  typename IdS<T, Z>::type a = Y{y};
  typename IdS<T, Z>::type b = Y{static_cast<Y&&>(y)};
  typename IdS<T, Z>::type c = Y{d};
}
template <class T> typename IdS<T, Z>::type ret1(T) { Y y{}; return Y{y}; }
template <class T> typename IdS<T, Z>::type ret2(T) { Y y{}; return Y{static_cast<Y&&>(y)}; }
template <class T> typename IdS<T, Z>::type ret3(T) { Dv d{}; return Y{d}; }
template <class T> typename IdS<T, Z>::type ok(T) {
  Y y{};
  typename IdS<T, Z>::type a = {y};
  return {y};
}
void f() {
  var(0);
  ret1(0);
  ret2(0);
  ret3(0);
  ok(0);
}
