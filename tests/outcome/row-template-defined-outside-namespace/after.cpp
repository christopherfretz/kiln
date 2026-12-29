template <class T> extern T v;
int g() { return v<int>; }
template <class T> T v;
