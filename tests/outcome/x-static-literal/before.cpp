void sink(const int*); void sink(const char* const*);
inline void put(const int* p = (const int[]){1, 2}) { sink(p); }
inline void text(const char* const* p = (const char* const[]){"a", "b"}) { sink(p); }
template<class T> void typed(const T* p = (const T[]){1, 2}) { sink(p); }
inline void line(const int* p = (const int[]){1, __builtin_LINE()}) { sink(p); }
struct Pointer { const int* p = (const int[]){1, 2}; };
void argument() { put(); }
void strings() { text(); }
void instantiated() { typed<int>(); }
void located() { line(); }
void member() { Pointer s; sink(s.p); }
void list() { sink(Pointer{}.p); }
void own() { static const int* p = (const int[]){1, 2}; sink(p); }
inline void kept(const int* p = (const int[]){1, 2}) { sink(p); }
void same() { kept(); kept(); }
