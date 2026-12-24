// [class.mfct]/1, [class.nest]/2, [temp.expl.spec], [class.local]: a class's
// own members declared or defined elsewhere than in their class (a nested
// class defined outside its class, a member specialized for one argument, a
// member class specialization), those of a local class and overrides are its
// members in full, whoever befriends them (WP-5993, the opposite of
// befriended-virtual-member-run.cpp).
//@ expect: run
//@ std: c++20
//@ requires: target-lp64
//@ stdout: 16 16 16 8 4 16 16 6 0
extern "C" int printf(const char*, ...);
struct O { struct N; virtual ~O(); };
struct O::N { virtual int f(); int i; };
O::~O() {} int O::N::f() { return 1; }
template<class T> struct T1 { struct In; virtual int g(); T i; };
template<class T> struct T1<T>::In { virtual int h() { return 2; } T k; };
template<class T> int T1<T>::g() { return 3; }
template<> int T1<char>::g() { return 4; }
template<> struct T1<long>::In { virtual int h() { return 5; } In& operator=(const In&) = delete; };
struct Z { friend int O::N::f(); template<class U> friend struct T1; int i; };
struct D : T1<int> { int g() override { return 6; } friend int T1<int>::g(); };
int main() { struct L { virtual int q() { return 7; } friend struct W; int i; };
 T1<int>::In a{}; D d; T1<int>* p = &d;
 printf("%d %d %d %d %d %d %d %d %d\n", (int)sizeof(O::N), (int)sizeof(T1<int>), (int)sizeof(a), (int)sizeof(T1<long>::In), (int)sizeof(Z), (int)sizeof(D), (int)sizeof(L), p->g(), __is_assignable(T1<long>::In&, const T1<long>::In&)); }
