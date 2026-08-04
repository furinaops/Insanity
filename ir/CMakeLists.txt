cmake_minimum_required(VERSION 3.20)
# C enabled because LLVM's FindLibEdit module runs check_include_file(),
# which requires the C language (fails under CMake >= 4 otherwise).
project(insanity_ir C CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(LLVM 22.1 REQUIRED CONFIG)

add_executable(insanity_ir
  src/main.cpp
  src/ir.cpp
  src/llvm_backend.cpp
)

set_target_properties(insanity_ir PROPERTIES OUTPUT_NAME insanity-ir)

target_include_directories(insanity_ir PRIVATE include ${LLVM_INCLUDE_DIRS})

add_compile_definitions(${LLVM_DEFINITIONS})

if(TARGET LLVM)
  target_link_libraries(insanity_ir PRIVATE LLVM)
else()
  target_link_libraries(insanity_ir PRIVATE ${LLVM_LIBRARIES})
endif()
