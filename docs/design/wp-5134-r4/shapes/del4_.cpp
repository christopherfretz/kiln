namespace n { template <class T> struct Del { friend void del_f(int) = delete; T x{}; }; }
namespace n { struct E { friend void del_f(int) = delete; }; }
