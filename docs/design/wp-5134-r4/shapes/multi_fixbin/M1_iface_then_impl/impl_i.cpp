module pf;
namespace n { template <class U> class Fresh {}; void fresh(int); }
n::Fresh<int>* p; void g() { n::fresh(1); }
n::C<int> ci;
