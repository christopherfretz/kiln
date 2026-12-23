export module M;
export inline int n=0; export inline int next(){return ++n;}
export template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
export inline const int* mu=&X<int>::m;
