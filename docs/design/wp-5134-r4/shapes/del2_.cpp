namespace n { template <class T> struct Del { friend void del_f(int) = delete; T x{}; }; }
namespace n { void del_f(int); }
n::Del<int> d;
