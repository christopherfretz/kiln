struct S { unsigned x = 0; int y = 5; };
template <S V> struct Box {};
template <class T> int f() { return 1; }
int g() { return f<Box<S{}>>(); }
