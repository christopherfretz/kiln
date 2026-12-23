template<class T> struct A { static const int value; };
template<class T> const int A<T>::value = T::nope;
static_assert(sizeof(A<int>::value) == 4);
int main(){return 0;}
