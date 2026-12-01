"""Testes do mapa do repositório (python3 -m unittest scripts/mapa/test_mapa.py)."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import mapa  # noqa: E402


class TestMapa(unittest.TestCase):
    def test_resumo_rust_ignora_titulo(self):
        texto = "//! # sintonia-core\n//!\n//! Tipos de domínio.\nuse x;\n"
        self.assertEqual(mapa.resumo(texto, "Rust"), "Tipos de domínio.")

    def test_simbolos_rust(self):
        texto = "pub struct A;\nfn b() {}\nimpl Drop for A {}\n#[cfg(test)]\nmod tests {\n    fn c() {}\n}\n"
        nomes = [(s["nome"], s["tipo"], s["teste"]) for s in mapa.simbolos(texto, "Rust")]
        self.assertIn(("A", "struct", False), nomes)
        self.assertIn(("b", "fn", False), nomes)
        self.assertIn(("Drop for A", "impl", False), nomes)
        self.assertIn(("c", "fn", True), nomes)

    def test_textos_da_tela(self):
        texto = 'ui.button("Adicionar entrada…");\nlet k = "chave_interna";\ntracing::info!("log");\n'
        achados = [t["texto"] for t in mapa.textos_da_tela(texto)]
        self.assertEqual(achados, ["Adicionar entrada…"])

    def test_elegivel(self):
        self.assertTrue(mapa.elegivel("crates/x/src/lib.rs"))
        self.assertFalse(mapa.elegivel("target/debug/x.rs"))
        self.assertFalse(mapa.elegivel("docs/ia/indice.json"))
        self.assertFalse(mapa.elegivel(".env"))
        self.assertFalse(mapa.elegivel("assets/icone.png"))


if __name__ == "__main__":
    unittest.main()
