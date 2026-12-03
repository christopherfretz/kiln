#pragma once

template<class F> constexpr int call(F f) { return f(); }
template<class T> struct C { int f(int x = call([] { return 1; })); };
template<class T> inline int free_fn(T, int x = call([] { return 2; }));
template<> inline int C<int>::f(int x);
template<> inline int free_fn<int>(int, int x);

#ifdef USE_BEFORE_DEFINITION
int early_member() { return C<int>{}.f(); }
int early_function() { return free_fn(1); }
#endif

template<> inline int C<int>::f(int x) { return x + call([] { return 10; }); }
template<> inline int free_fn<int>(int, int x) { return x + call([] { return 20; }); }
