struct S { unsigned x = 0; int y = 5; };
template <S V> struct Box;
void h(Box<S{}> *);
#pragma weak h
