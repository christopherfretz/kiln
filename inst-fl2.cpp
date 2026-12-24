int fb();
template<class T> struct S { friend int fb() __asm__("lab_b"); };
S<int> s;
int k() { return fb(); }
