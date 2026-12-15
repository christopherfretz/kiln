template<class T> auto construct(T*) -> decltype(new T) {return new T;}
int* use_new() {return construct<int>(nullptr);}
template<class T> struct W { void f() requires requires(T t) { t.f(); } {} };
W<int> w;
template<class... T> struct Pack { void f() requires ((sizeof(T)>0) && ...) {} };
Pack<int,long> pack;
template<class T> bool eq(T a,T b) requires requires { a == b; } { return a == b; }
bool use_cmp() {return eq(1,2);}

namespace legacy {
struct Item { void f(); };
}
int use_constrained_members() {
  W<legacy::Item> ok;
  ok.f();
  pack.f();
  return 0;
}
