struct Tag {}; auto flag(Tag);
template <class T> struct X { T *p;
#ifdef B
  friend auto flag(Tag) { return 0; }
#endif
};
template <class> struct P;
namespace n { template <class A> A &id(A &); template <class A> A &&mv(A &); template <class A> void cr(const A &); void any(...); void vp(void *); template <class A> A pr(); template<class A> void tp(A*); }
template <class T, class U> concept C = requires(T t, U &u, U *p, U *q) { typename P<decltype((reinterpret_cast<char &>(u)))>; };
constexpr bool c = C<int *, X<int>>;
template <class T> concept Seen = requires { flag(T{}); };
int main() { return Seen<Tag> ? 50 : 7; }
