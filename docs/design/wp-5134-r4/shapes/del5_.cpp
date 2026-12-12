namespace n { template <class T> struct Del { friend void del_f(int) = delete; T x{}; }; }
namespace n { template <class T> struct Del2 { friend void del_f(int) = delete; T x{}; }; }
n::Del<int> d;
