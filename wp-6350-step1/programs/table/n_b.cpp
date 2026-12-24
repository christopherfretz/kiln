struct Tag {}; auto flag(Tag);
template <class T> struct X { T *p;
#ifdef B
  friend auto flag(Tag) { return 0; }
#endif
};
int f(float, char *); int f(float, double);
template <class T, class U> concept C = requires(T t, U &u) { u.*(int U::*)nullptr; };
int k(int *);
template <class T, class U> concept D = C<T, U> && requires(T t) { k(t); };
constexpr bool c = D<int *, X<int>>;
template <class T> concept Seen = requires { flag(T{}); };
int main() { return Seen<Tag> ? 50 : 7; }
