# Third-party notices

Calls between you and your employees run on your computer, with the work of others.

## Models

OmegaStar does not ship these. When you turn Calls on, it fetches them from the pages below.

- **Hearing:** [Parakeet TDT-CTC 110M](https://huggingface.co/nvidia/parakeet-tdt_ctc-110m) by NVIDIA, licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). It was changed: the sherpa-onnx project converted it to ONNX, made it smaller with 8-bit numbers and [publishes it in that form](https://github.com/k2-fsa/sherpa-onnx/releases/tag/asr-models).
- **Speaking:** [Phonon 31M](https://huggingface.co/gradium/phonon-31m-en) and [its voices](https://huggingface.co/gradium/phonon-voices) by Gradium, licensed under [Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0).
- **Noticing a voice:** [Silero VAD](https://github.com/snakers4/silero-vad), copyright (c) 2020-present Silero Team, licensed under [MIT](https://github.com/snakers4/silero-vad/blob/master/LICENSE), in the [ONNX form](https://huggingface.co/onnx-community/silero-vad) of the ONNX Community.
- **Knowing when you have finished:** [Smart Turn v3](https://huggingface.co/pipecat-ai/smart-turn-v3), copyright (c) 2024-2025 Daily, licensed under [BSD 2-Clause](https://github.com/pipecat-ai/smart-turn/blob/main/LICENSE).

## Libraries

These are part of the app.

- [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx), licensed under [Apache 2.0](https://github.com/k2-fsa/sherpa-onnx/blob/v2.0.4/LICENSE). It carries, under the same licence, [kaldi-native-fbank](https://github.com/csukuangfj/kaldi-native-fbank), [kaldi-decoder](https://github.com/k2-fsa/kaldi-decoder), [kaldi-hmm-gmm](https://github.com/csukuangfj/kaldi-hmm-gmm), [kaldi_native_io](https://github.com/csukuangfj/kaldi_native_io), [kaldifst](https://github.com/k2-fsa/kaldifst), [OpenFst](https://www.openfst.org) and [simple-sentencepiece](https://github.com/pkufool/simple-sentencepiece); [utf8proc](https://github.com/JuliaStrings/utf8proc), copyright (c) 2014-2021 Steven G. Johnson, Jiahao Chen, Tony Kelman, Jonas Fonseca and others, copyright (c) 2009, 2013 Public Software Group e. V., Berlin, Germany, under the MIT licence, with data under [Unicode's licence](https://github.com/JuliaStrings/utf8proc/blob/master/LICENSE.md); and [KISS FFT](https://github.com/mborgerding/kissfft), copyright (c) 2003-2010 Mark Borgerding, under the BSD 3-Clause licence.
- [ONNX Runtime](https://github.com/microsoft/onnxruntime), copyright (c) Microsoft Corporation, under the MIT licence. What it carries itself is in [its own notices](https://github.com/microsoft/onnxruntime/blob/main/ThirdPartyNotices.txt).
- [Opus](https://opus-codec.org), copyright 2001-2023 Xiph.Org, Skype Limited, Octasic, Jean-Marc Valin, Timothy B. Terriberry, CSIRO, Gregory Maxwell, Mark Borgerding, Erik de Castro Lopo, Mozilla, Amazon, under the BSD 3-Clause licence and the [patent licences](https://opus-codec.org/license/) its page lists.

### The MIT licence

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

### The BSD 3-Clause licence

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.
3. Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission. For Opus, that is the name of Internet Society, IETF or IETF Trust and the names of specific contributors.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
