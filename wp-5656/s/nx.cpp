namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P(); int m; }; P &g(int); P &gn(int) noexcept; P *pp;
template<int> struct R; 
void f(int n, P &r) {
  R<noexcept(typeid(g(n))) + 2 * noexcept(typeid(gn(n))) + 4 * noexcept(typeid(r)) + 8 * noexcept(typeid(*pp)) + 16*noexcept(typeid(g(n).m))> a;
  auto l = [=] { R<noexcept(typeid(g(n))) + 2 * noexcept(typeid(gn(n))) + 4 * noexcept(typeid(r)) + 8 * noexcept(typeid(*pp))+ 16*noexcept(typeid(g(n).m))> b; };
}
