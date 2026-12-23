#pragma once
struct P { virtual ~P() {} int id = 0; };
inline P mko(int n) { P p; p.id = n; return p; }
template<int I> P vo = mko(I);
template<int I> struct A { static P o; static P &r; };
template<int I> P A<I>::o = mko(I);
template<int I> P &A<I>::r = vo<I>;
template<class T> int s1() { return A<5>::r.id; }
template<class T> int s2() { return vo<6>.id; }
template<class T> int s3() { return A<5>::o.id; }
