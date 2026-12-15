namespace legacy {
template<class T> struct R { static int h; static int get(); };
template<class T> struct R<T*> { static int h; static int get(); template<class U> static int cast(); };
template<class T> int R<T>::h = 1;
template<class T> int R<T>::get() { return 1; }
template<class T> int R<T*>::h = 2;
template<class T> int R<T*>::get() { return h; }
template<class T> template<class U> int R<T*>::cast() { return sizeof(U); }
template<> int R<char*>::h = 3;
template<> int R<float*>::get() { return 4; }
int use() { return R<short*>::get() + R<int*>::cast<long>(); }
}
