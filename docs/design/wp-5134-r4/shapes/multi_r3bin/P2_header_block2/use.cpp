namespace n { int b; }
namespace n { template <class U> class Fresh {}; void fresh(int); }
n::Fresh<int>* p;
