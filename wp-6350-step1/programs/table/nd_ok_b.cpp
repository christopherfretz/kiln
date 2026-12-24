struct Tag {}; auto flag(Tag);
template <class T> struct X { T *p;
#ifdef B
  friend auto flag(Tag) { return 0; }
#endif
};
int h(int *, int); int h(float, double); extern X<int> &r;
template <class T, class U> concept C = requires(T t, U &u) { h(t, r.*(int X<int>::*)nullptr); };
constexpr bool c = C<int *, X<int>>;
template <class T> concept Seen = requires { flag(T{}); };
int main() { return Seen<Tag> ? 50 : 7; }
