struct S {
  enum { s1 };
  typedef enum { s2 } SE;
  void m(decltype(s1));
  void m2(SE);
};
void h(decltype(S::s1)) {}
void h2(S::SE) {}
namespace W {
struct T { enum { w1 }; };
void h(decltype(T::w1)) {}
}
template<class X> struct TT { enum { tt1 }; };
void h3(decltype(TT<int>::tt1)) {}
void h4(decltype(TT<long>::tt1)) {}
