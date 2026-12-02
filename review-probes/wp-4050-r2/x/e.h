#pragma once
template<class F> constexpr int call(F f){return f();}
template<class U> struct C { int f(int x = call([]{return 1;})); };
template<> int C<int>::f(int x);
