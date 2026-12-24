// every non-pure virtual member function of every non-dependent class of the unit, by its mangled name
#include "clang/AST/ASTConsumer.h"
#include "clang/AST/ASTContext.h"
#include "clang/AST/GlobalDecl.h"
#include "clang/AST/Mangle.h"
#include "clang/AST/RecursiveASTVisitor.h"
#include "clang/Frontend/CompilerInstance.h"
#include "clang/Frontend/FrontendAction.h"
#include "clang/Tooling/Tooling.h"
#include "clang/Tooling/CompilationDatabase.h"
#include "llvm/Support/raw_ostream.h"
#include <set>
using namespace clang;
struct V : RecursiveASTVisitor<V> {
  ASTContext &C; std::unique_ptr<MangleContext> M; std::set<const CXXMethodDecl *> Seen;
  V(ASTContext &C) : C(C), M(C.createMangleContext()) {}
  bool shouldVisitTemplateInstantiations() const { return true; }
  bool shouldVisitImplicitCode() const { return true; }
  void name(GlobalDecl G) { std::string S; llvm::raw_string_ostream O(S); M->mangleName(G, O); llvm::outs() << S; }
  void one(const CXXMethodDecl *D) {
    D = D->getCanonicalDecl();
    if (!D->isVirtual() || D->isDependentContext() || D->isInvalidDecl() || !Seen.insert(D).second) return;
    llvm::outs() << (D->isPureVirtual() ? "pure\t" : "virt\t");
    if (auto *X = dyn_cast<CXXDestructorDecl>(D)) name(GlobalDecl(X, Dtor_Complete)); else name(GlobalDecl(D));
    const FunctionDecl *Def = nullptr;
    llvm::outs() << '\t' << (D->isImplicit() ? "implicit " : "") << (D->isDeleted() ? "deleted " : "") << (D->isConsteval() ? "consteval " : "") << (D->hasBody(Def) ? "body" : "nobody")
                 << (D->isVirtualAsWritten() ? "" : " not-written") << (D->getTemplateInstantiationPattern() ? " inst" : "")
                 << '\t' << D->getLocation().printToString(C.getSourceManager()) << '\n';
  }
  bool VisitCXXRecordDecl(CXXRecordDecl *R) {
    if (!R->isThisDeclarationADefinition() || R->isDependentContext()) return true;
    for (auto *D : R->methods()) one(D);
    return true;
  }
};
struct Con : ASTConsumer { void HandleTranslationUnit(ASTContext &C) override { V(C).TraverseDecl(C.getTranslationUnitDecl()); } };
struct Act : ASTFrontendAction { std::unique_ptr<ASTConsumer> CreateASTConsumer(CompilerInstance &, llvm::StringRef) override { return std::make_unique<Con>(); } };
int main(int c, char **v) {
  std::vector<std::string> A(v, v + c); A[0] = "/usr/lib/llvm-22/bin/clang++"; A.push_back("-fsyntax-only");
  IntrusiveRefCntPtr<FileManager> F(new FileManager(FileSystemOptions()));
  tooling::ToolInvocation I(A, std::make_unique<Act>(), F.get()); return !I.run();
}
