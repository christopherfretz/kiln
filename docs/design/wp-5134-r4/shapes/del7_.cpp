namespace n { void del_f(int); template <class T> struct A { friend void del_f(int) = delete; T x{}; }; }
