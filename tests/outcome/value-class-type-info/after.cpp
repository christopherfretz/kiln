struct S { unsigned x = 0; int y = 5; };
namespace std { class type_info; }
template <S V> struct Box;
const void *g() { return &typeid(Box<S{}> *); }
