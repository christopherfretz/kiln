namespace n { struct S { ~S(); }; template<class T> struct CT { ~CT(); void z(){ this->~CT(); this->CT::~CT(); } }; }
template<class T> void c(T* p) { p->~T(); p->T::~T(); }
template<class T> void c2(n::CT<T>* p) { p->n::template CT<T>::~CT(); }
void d(n::S* p) { p->~S(); p->S::~S(); p->n::S::~S(); c(p); c2((n::CT<int>*)0); }
