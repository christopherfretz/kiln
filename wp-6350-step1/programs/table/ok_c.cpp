struct Tag {}; auto flag(Tag);
template <class T> struct X { T *p;
#ifdef B
  friend auto flag(Tag) { return 0; }
#endif
};
template <class A> int h(A &, int *, int);
template <class T, class U> concept C = requires(T t, U &u) { h(static_cast<U &>(u), t, 1); };
constexpr bool c = C<int *, X<int>>;
template <class T> concept Seen = requires { flag(T{}); };
int main() { return Seen<Tag> ? 50 : 7; }
