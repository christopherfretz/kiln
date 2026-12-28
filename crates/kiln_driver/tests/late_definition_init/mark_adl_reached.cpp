// `first` is instantiated for the variable `makes`; `reads` only reaches it, and depends as much on the `size` that is
// declared after both uses.
template <class T> char size(T);
template <class T> constexpr int first() { return sizeof(size(T())); }
template <class T> int makes = first<T>();
template <class T> int reads = first<T>() + 1;
namespace N { struct A {}; }
int use() { return makes<N::A> * 10 + reads<N::A>; }
namespace N { int size(A); }
int main() { return use(); }
