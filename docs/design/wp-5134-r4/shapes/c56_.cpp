namespace n { template <class T> struct C1 { friend void fresh(int); }; struct E { friend void fresh(int) {} }; template <class T> struct C2 { friend void fresh(int); }; }
n::C1<int> c1;
