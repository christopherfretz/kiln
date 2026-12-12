namespace n { template <class T> struct Del { friend void del_f(int) = delete; T x{}; }; }
n::Del<int> d;
