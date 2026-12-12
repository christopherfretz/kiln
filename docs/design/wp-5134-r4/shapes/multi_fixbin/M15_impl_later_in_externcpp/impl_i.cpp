module pf;
extern "C++" { namespace n { template <class U> class Fresh {}; void fresh(int); } }
n::Fresh<int>* p;
n::C<int> ci;
