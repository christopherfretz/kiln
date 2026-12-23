export module f;
export template <class T> struct C { static constexpr int v = 1; int f(); };
export template <class T> struct C<T *> { static constexpr int v = 2; int f() { return 2; } };
export template <class T> constexpr int w = 3;
export template <class T> constexpr int w<T *> = 4;
