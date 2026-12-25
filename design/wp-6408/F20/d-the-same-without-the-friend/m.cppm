export module m;
int cnt = 0;
export int nx() { return ++cnt; }
export template <class T> int v = nx();
export template <class T> int fv() { return v<T>; }
export int in();
module :private;
int in() { return fv<int>(); }
