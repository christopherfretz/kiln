struct S { unsigned x = 0; int y = 5; };
template <S V> struct Box { int get() { return 1; } };
template struct Box<S{}>;
