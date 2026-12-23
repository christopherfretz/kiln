int f(int);
template<class T> int vt=f(4000+sizeof(T));
template<class T> int fn(){ return vt<T>; }
int (*p9)()=&fn<long>;
int (*p12)()=&fn<short*>;
int w21=vt<long>;
