struct Tag {}; auto flag(Tag);
template <class T> struct X { T *p;
#ifdef B
  friend auto flag(Tag) { return 0; }
#endif
};
namespace n { int f(float, char *); int f(float, double); }
template <class T, class U> concept C = requires(T t, U &u) { n::f(t, u.*(int U::*)nullptr); };
constexpr bool c = C<int *, X<int>>;
template <class T> concept Seen = requires { flag(T{}); };
int main() { return Seen<Tag> ? 50 : 7; }
