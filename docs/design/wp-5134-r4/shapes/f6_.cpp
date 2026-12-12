namespace n { template <class T> class C { template <class U> friend class Fresh; }; }
namespace n { template <class U> class Fresh {}; }
n::Fresh<int>* p;
