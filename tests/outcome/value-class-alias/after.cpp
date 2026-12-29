struct S { unsigned x = 0; int y = 5; };
template <S V> struct Box { static int get() { return 1; } };
using T = Box<S{}>;
int g() { return T::get(); }
