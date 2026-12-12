module;
namespace n { int gmf; }
module pf;
namespace n { template <class U> class Fresh {}; void fresh(int); }
n::Fresh<int>* p;
