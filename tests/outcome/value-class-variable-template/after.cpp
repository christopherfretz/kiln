struct S { unsigned x = 0; int y = 5; };
template <S V> int v = 1;
int g() { return v<S{}>; }
