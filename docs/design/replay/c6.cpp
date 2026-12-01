int x_;
namespace outer { char v; 
#ifdef POST
 namespace lib { long v; } }
namespace outer { namespace user { using namespace outer::lib; static_assert(sizeof(v) == sizeof(long)); } }
#else
}
namespace lib { long v; }
namespace outer { namespace user { using namespace lib; static_assert(sizeof(v) == 1); } }
#endif
