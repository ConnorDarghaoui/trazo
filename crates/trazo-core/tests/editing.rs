#![forbid(unsafe_code)]
//! @file editing.rs
//! @brief Pruebas de máscaras, rellenos, transformaciones y reglas.

use trazo_core::{Dimensiones, Error, Mascara, Regla};

#[test]
fn recortar_lazo_concavo_y_rellenar_sin_saltar_esquinas() -> Result<(), Error> {
    let d = Dimensiones::crear(5, 5)?;
    let m = Mascara::seleccionar(d, &[(0, 0), (4, 0), (4, 2), (2, 2), (2, 4), (0, 4)])?;
    assert_eq!(m.puntos().count(), 12);
    assert!(!m.contiene((2, 2)));
    assert!(!m.contiene((u32::MAX, 0)));
    let mut pixeles = [[0; 4]; 25];
    pixeles[1] = [255; 4];
    pixeles[5] = [255; 4];
    assert_eq!(
        Mascara::region(d, &pixeles, (0, 0), None)?.puntos().count(),
        1
    );
    assert_eq!(
        Mascara::region(d, &pixeles, (1, 1), Some(&m))?
            .puntos()
            .count(),
        9
    );
    assert!(Mascara::region(d, &pixeles, (4, 4), Some(&m)).is_err());
    assert!(Mascara::seleccionar(d, &[(5, 0), (0, 0)]).is_err());
    assert!(Mascara::seleccionar(d, &[(0, 0), (1, 1), (2, 2)]).is_err());
    Ok(())
}

#[test]
fn transformar_desde_el_original_y_recortar_al_borde() -> Result<(), Error> {
    let d = Dimensiones::crear(7, 7)?;
    let m = Mascara::seleccionar(d, &[(4, 3), (2, 3)])?;
    let mut pixeles = [[0; 4]; 49];
    pixeles[23] = [1; 4];
    pixeles[24] = [2; 4];
    pixeles[25] = [3; 4];
    let copia = m.copiar(&pixeles)?;
    assert_eq!(
        copia.transformar(None, 1., 90.)?.collect::<Vec<_>>(),
        [(3, 2, [1; 4]), (3, 3, [2; 4]), (3, 4, [3; 4])]
    );
    assert_eq!(copia.transformar(Some((0, 0)), 1., 0.)?.count(), 2);
    assert_eq!(copia.transformar(None, 2., 0.)?.count(), 12);
    assert!(copia.transformar(None, 0., 0.).is_err());
    assert!(copia.transformar(None, 1., f64::NAN).is_err());
    assert_eq!(
        copia.transformar(None, 1., 0.)?.next(),
        Some((2, 3, [1; 4]))
    );
    Ok(())
}

#[test]
fn ajustar_reglas_al_inicio_del_trazo() -> Result<(), Error> {
    let d = Dimensiones::crear(128, 128)?;
    let a = (20, 10);
    let b = (10, 50);
    assert_eq!(Regla::Circular((10, 10)).proyectar(a, b, d), Some((10, 20)));
    assert_eq!(
        Regla::Perspectiva((0, 0)).proyectar(a, b, d),
        Some((28, 14))
    );
    assert_eq!(
        Regla::Paralela((2, 3), (7, 3)).proyectar(a, b, d),
        Some((10, 10))
    );
    assert_eq!(Regla::Paralela(a, a).proyectar(a, b, d), None);
    Ok(())
}

#[test]
fn limitar_la_mascara_del_recorte_a_sus_dimensiones() -> Result<(), Error> {
    let d = Dimensiones::crear(512, 320)?;
    let pixeles = vec![[255; 4]; 512 * 320];
    let rectangulo = Mascara::seleccionar(d, &[(128, 128), (255, 255)])?;
    assert_eq!(rectangulo.memoria_bytes(), 0);
    assert_eq!(rectangulo.copiar(&pixeles)?.memoria_bytes(), 65536);
    let lazo = Mascara::seleccionar(d, &[(128, 128), (256, 128), (256, 256), (128, 256)])?;
    assert_eq!(lazo.memoria_bytes(), 20480);
    let copia = lazo.copiar(&pixeles)?;
    assert_eq!(copia.memoria_bytes(), 67584);
    assert_eq!(
        copia
            .transformar(None, 1., 0.)?
            .map(|(x, y, _)| (x, y))
            .collect::<Vec<_>>(),
        lazo.puntos().collect::<Vec<_>>()
    );
    Ok(())
}

#[test]
fn conservar_muestreo_al_rotar_45_grados() -> Result<(), Error> {
    let d = Dimensiones::crear(6, 6)?;
    let m = Mascara::seleccionar(d, &[(0, 0), (5, 5)])?;
    let colores = std::array::from_fn::<_, 36, _>(|i| [(i % 6) as u8, 0, 0, 255]);
    let copia = m.copiar(&colores)?;
    assert_eq!(
        copia
            .transformar(None, 1., 45.)?
            .find(|&(x, y, _)| (x, y) == (1, 4)),
        Some((1, 4, [3, 0, 0, 255]))
    );
    Ok(())
}

#[test]
fn rellenar_rectangulo_uniforme_sin_bits_y_conservar_huecos() -> Result<(), Error> {
    let d = Dimensiones::crear(7, 5)?;
    let limite = Mascara::seleccionar(d, &[(1, 1), (5, 3)])?;
    let mut pixeles = [[1; 4]; 35];
    for inicio in [(1, 1), (3, 2), (5, 3)] {
        let region = Mascara::region(d, &pixeles, inicio, Some(&limite))?;
        assert_eq!(region.memoria_bytes(), 0);
        assert!(region.puntos().eq(limite.puntos()));
    }
    pixeles[16] = [0; 4];
    let region = Mascara::region(d, &pixeles, (5, 3), Some(&limite))?;
    assert!(region.puntos().eq(limite.puntos().filter(|&p| p != (2, 2))));
    Ok(())
}

#[test]
fn comparar_relleno_con_conectividad_en_todas_las_imagenes_de_3_por_3() -> Result<(), Error> {
    let d = Dimensiones::crear(3, 3)?;
    for patron in 0u16..512 {
        let pixeles = std::array::from_fn::<_, 9, _>(|i| [((patron >> i) & 1) as u8; 4]);
        for inicio in 0..9 {
            let mut esperados = [false; 9];
            esperados[inicio] = true;
            for _ in 0..8 {
                for i in 0..9 {
                    if pixeles[i] == pixeles[inicio] {
                        esperados[i] |= (i >= 3 && esperados[i - 3])
                            || (i < 6 && esperados[i + 3])
                            || (i % 3 != 0 && esperados[i - 1])
                            || (i % 3 != 2 && esperados[i + 1]);
                    }
                }
            }
            let region = Mascara::region(
                d,
                &pixeles,
                ((inicio % 3) as u32, (inicio / 3) as u32),
                None,
            )?;
            for (i, esperado) in esperados.into_iter().enumerate() {
                assert_eq!(region.contiene(((i % 3) as u32, (i / 3) as u32)), esperado);
            }
        }
    }
    Ok(())
}
