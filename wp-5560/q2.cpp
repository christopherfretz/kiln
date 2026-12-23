using info = decltype(^^int);
struct S { int a; using M = int; static void f(); };
template<class T, info R = ^^T> struct Q1 {}; Q1<S> q1;
template<class T, info R = ^^typename T::M> struct Q2 {}; Q2<S> q2;
template<class T, info R = ^^T::f> struct Q3 {}; Q3<S> q3;
template<class T, info R = ^^S::a> struct Q4 {}; Q4<S> q4;
template<class T, bool R = (^^T::a == ^^T::a)> struct Q5 {}; Q5<S> q5;
template<class T, class U = int[(^^T::a == ^^T::a) + 1]> struct Q6 {}; Q6<S> q6;
template<class T, bool B = (sizeof(&T::a) > 1)> struct Q7 {}; Q7<S> q7;
