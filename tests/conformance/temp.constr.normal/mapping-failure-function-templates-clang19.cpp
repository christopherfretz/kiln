// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// the choice between function templates ([temp.func.order]/6.4).
// Clang 19 forms no normal form here,
// or no atom of it names the parameter: the value is 1, never 2.
//@ std: c++20
//@ expect: run
//@ requires: clang<22
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace U_fn_template {
template<class T> int q(T, int);
template<class T> requires (NxU<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_fn_template {
template<class T> int q(T, int);
template<class T> requires (NxN<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_fn_template_one {
template<class T> requires (NxU<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_fn_template_one {
template<class T> requires (NxN<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_fn_template_and {
template<class T> int q(T, int);
template<class T> requires (V<T> || NxU<Z, T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_fn_template_and {
template<class T> int q(T, int);
template<class T> requires (V<T> || NxN<Z, T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_earlier_wins {
template<class T> int q(T, int);
template<class T> requires (NxU<Z, T> || V<T>) int q(T, long);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_earlier_wins {
template<class T> int q(T, int);
template<class T> requires (NxN<Z, T> || V<T>) int q(T, long);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_b_fn {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> int q(T, int);
template<class T> requires (Ok<T> && (NxU<Z, T> || V<T>)) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_b_later_decides {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> int q(T, int);
template<class T> requires (Ok<T> && (NxU<Z, T> || V<T>)) int q(T, long);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_b_later_decides {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> int q(T, int);
template<class T> requires (Ok<T> && (NxN<Z, T> || V<T>)) int q(T, long);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_unsat {
template<class T> int q(T, int);
template<class T> requires NxU<Z, T> int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_unsat {
template<class T> int q(T, int);
template<class T> requires NxN<Z, T> int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_in_concept {
template<class T> concept Outer = NxU<Z, T> || V<T>;
template<class T> int q(T, int);
template<Outer T> int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_in_concept {
template<class T> concept Outer = NxN<Z, T> || V<T>;
template<class T> int q(T, int);
template<Outer T> int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_concept_id {
template<class T> concept Outer = NxU<Z, T> || V<T>;
template<class W> auto p(int) -> decltype((Outer<W> ? throw 0 : 0), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_concept_id {
template<class T> concept Outer = NxN<Z, T> || V<T>;
template<class W> auto p(int) -> decltype((Outer<W> ? throw 0 : 0), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_addr_template {
template<class T> int q(T, int);
template<class T> requires (NxU<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(static_cast<int (*)(W, int)>(q), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_addr_template {
template<class T> int q(T, int);
template<class T> requires (NxN<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(static_cast<int (*)(W, int)>(q), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_b_addr {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> int q(T, int);
template<class T> requires (Ok<T> && (NxU<Z, T> || V<T>)) int q(T, int);
template<class W> auto p(int) -> decltype(static_cast<int (*)(W, int)>(q), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
int main() {
  int bad = 0;
  bad += U_fn_template::n != 1;
  bad += N_fn_template::n != 1;
  bad += U_fn_template_one::n != 1;
  bad += N_fn_template_one::n != 1;
  bad += U_fn_template_and::n != 1;
  bad += N_fn_template_and::n != 1;
  bad += U_earlier_wins::n != 1;
  bad += N_earlier_wins::n != 1;
  bad += U_b_fn::n != 1;
  bad += U_b_later_decides::n != 1;
  bad += N_b_later_decides::n != 1;
  bad += U_unsat::n != 1;
  bad += N_unsat::n != 1;
  bad += U_in_concept::n != 1;
  bad += N_in_concept::n != 1;
  bad += U_concept_id::n != 1;
  bad += N_concept_id::n != 1;
  bad += U_addr_template::n != 1;
  bad += N_addr_template::n != 1;
  bad += U_b_addr::n != 1;
  return bad;
}
