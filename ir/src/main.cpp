// Insanity custom IR tool driver.
//
// usage: insanity-ir [--emit-llvm <file>] [--emit-obj <file>]
//                    [--freestanding] <input.insanity-ir>
//
// Parses the textual custom IR, lowers it to LLVM IR with LLVMBackend, then
// either prints the textual LLVM IR, writes it to a file (--emit-llvm), or
// emits a native object file (--emit-obj).
#include "insanity_ir/ir.h"
#include "insanity_ir/llvm_backend.h"

#include <cstdlib>
#include <fstream>
#include <iostream>
#include <sstream>
#include <string>

namespace {

std::string read_file(const std::string& path) {
  std::ifstream in(path, std::ios::in | std::ios::binary);
  if (!in) {
    std::cerr << "error: could not open '" << path << "'\n";
    std::exit(1);
  }
  std::ostringstream ss;
  ss << in.rdbuf();
  return ss.str();
}

bool write_file(const std::string& path, const std::string& content) {
  std::ofstream out(path, std::ios::out | std::ios::binary);
  if (!out) return false;
  out << content;
  out.close();
  return static_cast<bool>(out);
}

void usage() {
  std::cerr << "usage: insanity-ir [--emit-llvm <file>] [--emit-obj <file>] "
               "[--freestanding] <input.insanity-ir>\n";
  std::cerr << "  with no output flag, prints the LLVM IR to stdout\n";
}

}  // namespace

int main(int argc, char** argv) {
  std::string emit_llvm_path;
  std::string emit_obj_path;
  std::string input;
  bool force_freestanding = false;

  for (int i = 1; i < argc; ++i) {
    std::string arg = argv[i];
    if (arg == "--emit-llvm" && i + 1 < argc) {
      emit_llvm_path = argv[++i];
    } else if (arg == "--emit-obj" && i + 1 < argc) {
      emit_obj_path = argv[++i];
    } else if (arg == "--freestanding") {
      force_freestanding = true;
    } else if (arg == "-h" || arg == "--help") {
      usage();
      return 0;
    } else if (!arg.empty() && arg[0] == '-') {
      std::cerr << "error: unknown option '" << arg << "'\n";
      usage();
      return 1;
    } else {
      input = arg;
    }
  }

  if (input.empty()) {
    usage();
    return 1;
  }

  const std::string source = read_file(input);
  insanity::Program prog = insanity::parseIrText(source);

  const bool freestanding = force_freestanding || prog.freestanding;
  insanity::LLVMBackend backend(freestanding);

  std::string err;
  if (!backend.compile(prog, err)) {
    std::cerr << "error: " << err << "\n";
    return 1;
  }

  if (!emit_llvm_path.empty()) {
    if (!write_file(emit_llvm_path, backend.emit_ir())) {
      std::cerr << "error: could not write '" << emit_llvm_path << "'\n";
      return 1;
    }
  } else if (!emit_obj_path.empty()) {
    if (!backend.emit_object(emit_obj_path, err)) {
      std::cerr << "error: " << err << "\n";
      return 1;
    }
  } else {
    std::cout << backend.emit_ir();
  }

  return 0;
}
