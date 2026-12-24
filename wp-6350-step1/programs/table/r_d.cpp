struct Tag {}; auto flag(Tag);
template <class T> struct X { T *p;
#ifdef B
  friend auto flag(Tag) { return 0; }
#endif
};
int g2(int *);
template <class T, class U> concept C = requires(T t, U &u) { (void)static_cast<U &>(u), g2(t); };
constexpr bool c = C<int *, X<int>>;
template <class T> concept Seen = requires { flag(T{}); };
int main() { return Seen<Tag> ? 50 : 7; }
