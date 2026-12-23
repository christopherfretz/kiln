template<class T> struct A { static const int value; };
template<class T> const int A<T>::value = T::nope;
template<class T,class=decltype(A<T>::value)> int h(T){return 0;}
int hh=h(1);
int main(){return 0;}
