namespace n { template <class T> struct C1 { friend void fresh(int); }; template <class T> struct C2 { friend void fresh(int); friend void fresh(int) {} }; }
namespace n { void fresh(int); }
