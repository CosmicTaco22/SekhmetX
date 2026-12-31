// SPDX-License-Identifier: LGPL-3.0-or-later
//! Interactive Guided Clinical Measurements window (`0.9.48`).
//!
//! Provides nine structured radiological measurement calculators with reference
//! ranges, direct active-slice/volume extraction (L3 CT body composition,
//! 3D CT emphysema per lobe/zone, Curved MPR aortic cross-section), clipboard
//! summary export, and one-click insertion into the Report Editor.

use eframe::egui;

use crate::frame::Pixels;
use crate::i18n::l;
use crate::imaging::guided_measurements::{
    AorticStation, CervicalNodeLevel, ClinicalFlag, EmphysemaResult, EvansInput, FieldStrength, GenantInput,
    L3BodyCompInput, LiverMrInput, MrpiInput, PatientSex, assess_aortic_station, classify_cervical_node,
    compute_emphysema_from_volume, compute_evans_callosal, compute_genant_grade, compute_l3_body_composition,
    compute_liver_pdff_iron, compute_mrpi, compute_nasopharynx_an, estimate_l3_areas_from_hu_slice,
};
use crate::imaging::breast_mr::{
    BreastBpe, BreastDensity, BreastDcePixelMaps, BreastMrInput, BreastSide, KineticSample,
    compute_breast_dce_pixel_maps, compute_breast_mr_kinetics,
};
use crate::imaging::couinaud::{
    CouinaudSegment, LiRadsCategory, LiverLesionEntry, classify_couinaud_segment,
    format_couinaud_report,
};
use crate::imaging::dental_cbct::{
    assess_dental_implant_site, fdi_tooth_info, render_dental_cross_section,
    render_dental_panoramic,
};
use crate::imaging::lesion_followup::{LesionTimepoint, compute_lesion_followup};
use crate::imaging::mammo_hanging::{BreastDensityEstimate, compute_breast_density_mask};
use crate::imaging::mr_quant::{
    DwiSample, MrQuantMode, ToftsSample, compute_dsc_perfusion, compute_dsc_perfusion_pixel_maps,
    compute_dti_metrics, compute_dwi_ivim, compute_extended_tofts,
};
use crate::imaging::nuclear_medicine::{
    NucMedStudy, compute_dmsa_and_thyroid, compute_gastric_emptying, compute_geometric_mean_image,
    compute_hida_gbef, compute_parathyroid_mibi, compute_renogram, compute_salivary_scintigraphy,
};
use crate::imaging::pet_burden::{
    PetBurdenConfig, PetBurdenResult, PetThresholdMode, PetTracer, compute_pet_burden_from_volume,
};
use crate::imaging::pirads_lungrads::{
    LungNoduleInput, NoduleAttenuation, NoduleGuideline, PiRadsInput, ProstateLevel, ProstateSide,
    ProstateZone, compute_lung_nodule_workup, compute_pirads_v21,
};
use crate::imaging::specialty_measurements::{
    compute_bohler, compute_coronary_calcium, compute_ctr, compute_ellipsoid_volume, compute_hka,
    compute_lld, compute_qca,
};
use crate::imaging::suv::{PatientSexForLbm, SuvNormalization, suv_normalization_multiplier};
use crate::ui::theme;

use super::ViewerApp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum GuidedToolTab {
    #[default]
    Mrpi,
    EvansCallosal,
    L3BodyComp,
    LiverMr,
    Emphysema,
    Genant,
    AorticCpr,
    CervicalNodes,
    Nasopharynx,
    LesionFollowUp,
    PetBurden,
    BreastMr,
    NuclearMed,
    MrQuant,
    EllipsoidCtr,
    OrthoSuite,
    CoronaryCalcium,
    CathLabQca,
    PiRads,
    LungNodule,
    CouinaudLiver,
    DentalCbct,
    DualEnergy,
}

impl GuidedToolTab {
    pub const ALL: [Self; 23] = [
        Self::Mrpi,
        Self::EvansCallosal,
        Self::L3BodyComp,
        Self::LiverMr,
        Self::Emphysema,
        Self::Genant,
        Self::AorticCpr,
        Self::CervicalNodes,
        Self::Nasopharynx,
        Self::LesionFollowUp,
        Self::PetBurden,
        Self::BreastMr,
        Self::NuclearMed,
        Self::MrQuant,
        Self::EllipsoidCtr,
        Self::OrthoSuite,
        Self::CoronaryCalcium,
        Self::CathLabQca,
        Self::PiRads,
        Self::LungNodule,
        Self::CouinaudLiver,
        Self::DentalCbct,
        Self::DualEnergy,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mrpi => l("MRPI & MRPI 2.0", "MRPI y MRPI 2.0"),
            Self::EvansCallosal => l("Evans & Callosal", "Evans y Calloso"),
            Self::L3BodyComp => l("L3 Body Composition", "Composición corporal L3"),
            Self::LiverMr => l("MR Liver Fat & Iron", "Grasa y hierro hepático RM"),
            Self::Emphysema => l("CT Emphysema", "Enfisema TC"),
            Self::Genant => l("Genant Spine", "Fractura vertebral Genant"),
            Self::AorticCpr => l("Aortic Diameters", "Diámetros aórticos"),
            Self::CervicalNodes => l("Cervical Lymph Nodes", "Ganglios cervicales"),
            Self::Nasopharynx => l("Nasopharynx (A/N)", "Nasofaringe (A/N)"),
            Self::LesionFollowUp => l("Lesion Follow-Up & VDT", "Seguimiento lesional y TDV"),
            Self::PetBurden => l("PET Tumour Burden", "Carga tumoral PET"),
            Self::BreastMr => l("Breast MRI & Mammo", "RM mamaria y Mamografía"),
            Self::NuclearMed => l("Nuclear Medicine", "Medicina nuclear"),
            Self::MrQuant => l("MR Diffusion & Perfusion", "Difusión y perfusión RM"),
            Self::EllipsoidCtr => l("Ellipsoid Volume & CTR", "Volumen elipsoide y ICT"),
            Self::OrthoSuite => l("Ortho (LLD · HKA · Böhler)", "Ortopedia (LLD · HKA · Böhler)"),
            Self::CoronaryCalcium => l("Coronary Calcium (CAC-DRS)", "Calcio coronario (CAC-DRS)"),
            Self::CathLabQca => l("Cath-Lab QCA", "QCA hemodinamia"),
            Self::PiRads => l("Prostate PI-RADS v2.1", "Próstata PI-RADS v2.1"),
            Self::LungNodule => l("Lung Nodule (Lung-RADS)", "Nódulo pulmonar (Lung-RADS)"),
            Self::CouinaudLiver => l("Couinaud Liver Segments", "Segmentos hepáticos Couinaud"),
            Self::DentalCbct => l("Dental CBCT & Panoramic", "CBCT dental y Panorámica"),
            Self::DualEnergy => l("Dual-Energy / Spectral CT (Beta)", "TC Dual / Espectral (Beta)"),
        }
    }
}

pub(crate) struct GuidedMeasurementsState {
    pub open: bool,
    pub tab: GuidedToolTab,
    // 1. MRPI
    pub pons_mm2: f64,
    pub midbrain_mm2: f64,
    pub mcp_mm: f64,
    pub scp_mm: f64,
    pub third_vent_mm: f64,
    pub mrpi_frontal_horns_mm: f64,
    pub use_mrpi_2: bool,
    // 2. Evans & Callosal
    pub evans_fh_mm: f64,
    pub evans_skull_mm: f64,
    pub callosal_deg: f64,
    pub use_callosal: bool,
    // 3. L3 Body Composition
    pub l3_sma: f64,
    pub l3_smd: f64,
    pub l3_vat: f64,
    pub l3_sat: f64,
    pub l3_imat: f64,
    pub l3_height_cm: f64,
    pub l3_weight_kg: f64,
    pub l3_sex: PatientSex,
    // 4. MR Liver
    pub liver_use_direct_pdff: bool,
    pub liver_direct_pdff: f64,
    pub liver_ip: f64,
    pub liver_op: f64,
    pub liver_use_direct_r2: bool,
    pub liver_direct_r2: f64,
    pub liver_echoes: Vec<(f64, f64)>,
    pub liver_field: FieldStrength,
    // 5. CT Emphysema
    pub emphysema_result: Option<EmphysemaResult>,
    pub emphysema_status: Option<String>,
    // 6. Genant
    pub genant_level: String,
    pub genant_ant: f64,
    pub genant_mid: f64,
    pub genant_post: f64,
    pub genant_ref_post: f64,
    pub genant_use_ref: bool,
    // 7. Aortic
    pub aortic_station: AorticStation,
    pub aortic_max_mm: f64,
    pub aortic_min_mm: f64,
    // 8. Cervical Nodes
    pub node_level: CervicalNodeLevel,
    pub node_short_mm: f64,
    pub node_long_mm: f64,
    // 9. Nasopharynx
    pub np_adenoid_mm: f64,
    pub np_space_mm: f64,
    // 10. Lesion Follow-Up & VDT
    pub lesion_label: String,
    pub lesion_use_direct_vol: bool,
    pub lesion_points: Vec<LesionTimepoint>,
    // 11. PET Tumour Burden
    pub pet_cfg: PetBurdenConfig,
    pub pet_result: Option<PetBurdenResult>,
    pub pet_status: Option<String>,
    // 12. Breast MRI Kinetics & Landmarks
    pub breast_side: BreastSide,
    pub breast_clock: u8,
    pub breast_density: BreastDensity,
    pub breast_bpe: BreastBpe,
    pub breast_dist_nipple: f64,
    pub breast_dist_skin: f64,
    pub breast_dist_pec: f64,
    pub breast_samples: Vec<KineticSample>,
    // 13. Nuclear Medicine Scintigraphy
    pub nm_study: NucMedStudy,
    pub nm_reno_l_uptake: f64,
    pub nm_reno_r_uptake: f64,
    pub nm_reno_l_tmax: f64,
    pub nm_reno_r_tmax: f64,
    pub nm_reno_l_thalf: f64,
    pub nm_reno_r_thalf: f64,
    pub nm_ge_ant: [f64; 4],
    pub nm_ge_post: [f64; 4],
    pub nm_hida_gb_pre: f64,
    pub nm_hida_bg_pre: f64,
    pub nm_hida_gb_post: f64,
    pub nm_hida_bg_post: f64,
    pub nm_dmsa_l_ant: f64,
    pub nm_dmsa_l_post: f64,
    pub nm_dmsa_r_ant: f64,
    pub nm_dmsa_r_post: f64,
    pub nm_raiu_neck: f64,
    pub nm_raiu_thigh: f64,
    pub nm_raiu_std: f64,
    pub nm_raiu_bg: f64,
    pub nm_para_early: [f64; 3],
    pub nm_para_delayed: [f64; 3],
    pub nm_para_delay_h: f64,
    pub nm_sal_parotid_l: [f64; 2],
    pub nm_sal_parotid_r: [f64; 2],
    pub nm_sal_submand_l: [f64; 2],
    pub nm_sal_submand_r: [f64; 2],
    pub nm_sal_bg: f64,
    // 14. MR Diffusion, DTI & Perfusion
    pub mrq_mode: MrQuantMode,
    pub mrq_dwi: Vec<DwiSample>,
    pub mrq_l1: f64,
    pub mrq_l2: f64,
    pub mrq_l3: f64,
    pub mrq_lesion_cbv: f64,
    pub mrq_ref_cbv: f64,
    pub mrq_lesion_cbf: f64,
    pub mrq_ref_cbf: f64,
    pub mrq_mtt_s: f64,
    pub mrq_tmax_s: f64,
    pub mrq_tofts_t0: f64,
    pub mrq_tofts_hct: f64,
    pub mrq_tofts: Vec<ToftsSample>,
    // 15. Ellipsoid Volume & CTR
    pub ell_label: String,
    pub ell_d1: f64,
    pub ell_d2: f64,
    pub ell_d3: f64,
    pub ell_use_psa: bool,
    pub ell_psa: f64,
    pub ctr_cardiac: f64,
    pub ctr_thoracic: f64,
    // 16. Orthopaedics (LLD, HKA, Böhler)
    pub ortho_r_femur: f64,
    pub ortho_r_tibia: f64,
    pub ortho_l_femur: f64,
    pub ortho_l_tibia: f64,
    pub ortho_hka_side: String,
    pub ortho_hka_deg: f64,
    pub ortho_bohler_side: String,
    pub ortho_bohler_deg: f64,
    // 17. Per-Vessel Coronary Calcium (CAC-DRS)
    pub cac_lm: f64,
    pub cac_lad: f64,
    pub cac_lcx: f64,
    pub cac_rca: f64,
    // 18. Cath-Lab QCA
    pub qca_vessel: String,
    pub qca_prox_rvd: f64,
    pub qca_dist_rvd: f64,
    pub qca_mld: f64,
    pub qca_len: f64,
    pub qca_use_bif: bool,
    pub qca_bif_deg: f64,
    // PET SUL / SUVglc normalization
    pub pet_suv_norm: SuvNormalization,
    pub pet_sex: PatientSexForLbm,
    pub pet_weight_kg: f64,
    pub pet_height_cm: f64,
    pub pet_glucose_mg_dl: f64,
    // Breast DCE 6-colour pixel map preview
    pub breast_enh_thresh_pct: f32,
    pub breast_dce_map: Option<BreastDcePixelMaps>,
    pub breast_dce_tex: Option<egui::TextureHandle>,
    pub breast_dce_status: Option<String>,
    // 19. Prostate PI-RADS v2.1
    pub pirads: PiRadsInput,
    // 20. Lung Nodule (Fleischner 2017 / Lung-RADS v2022)
    pub lung_nodule: LungNoduleInput,
    // Mammography Fibroglandular Density Mask preview
    pub mammo_mask_est: Option<BreastDensityEstimate>,
    pub mammo_mask_tex: Option<egui::TextureHandle>,
    pub mammo_mask_status: Option<String>,
    // Nuclear Medicine ANT/POST Geometric Mean synthesized image preview
    pub nm_gm_flip_post: bool,
    pub nm_gm_tex: Option<egui::TextureHandle>,
    pub nm_gm_status: Option<String>,
    // MR Perfusion pixel-wise rCBV/Tmax map preview
    pub mr_perf_tex: Option<egui::TextureHandle>,
    pub mr_perf_status: Option<String>,
    // 21. Couinaud Liver Segments (I–VIII)
    pub couinaud_caudate: bool,
    pub couinaud_above_portal: bool,
    pub couinaud_left_mhv: bool,
    pub couinaud_lat_lhv: bool,
    pub couinaud_post_rhv: bool,
    pub couinaud_selected: CouinaudSegment,
    pub couinaud_diam_mm: f64,
    pub couinaud_desc: String,
    pub couinaud_lirads: LiRadsCategory,
    pub couinaud_lesions: Vec<LiverLesionEntry>,
    // 22. Dental CBCT & Panoramic (OPG)
    pub dental_fdi: u8,
    pub dental_ridge_mm: f64,
    pub dental_width_mm: f64,
    pub dental_imp_len_mm: f64,
    pub dental_imp_diam_mm: f64,
    pub dental_arch_radius_mm: f64,
    pub dental_slab_mm: f64,
    pub dental_arch_pos: f64,
    pub dental_mar: bool,
    pub dental_opg_tex: Option<egui::TextureHandle>,
    pub dental_xs_tex: Option<egui::TextureHandle>,
    pub dental_status: Option<String>,
    // 23. Dual-Energy / Spectral CT (Beta)
    pub de_mode: crate::imaging::dual_energy::SpectralMapMode,
    pub de_cfg: crate::imaging::dual_energy::DualEnergyConfig,
    pub de_low_series: Option<usize>,
    pub de_high_series: Option<usize>,
    pub de_tex: Option<egui::TextureHandle>,
    pub de_last_result: Option<crate::imaging::dual_energy::DualEnergySliceResult>,
    pub de_status: Option<String>,
}

impl Default for GuidedMeasurementsState {
    fn default() -> Self {
        Self {
            open: false,
            tab: GuidedToolTab::Mrpi,
            pons_mm2: 500.0,
            midbrain_mm2: 120.0,
            mcp_mm: 9.2,
            scp_mm: 3.8,
            third_vent_mm: 6.0,
            mrpi_frontal_horns_mm: 34.0,
            use_mrpi_2: true,
            evans_fh_mm: 36.0,
            evans_skull_mm: 128.0,
            callosal_deg: 105.0,
            use_callosal: true,
            l3_sma: 140.0,
            l3_smd: 42.0,
            l3_vat: 95.0,
            l3_sat: 160.0,
            l3_imat: 8.0,
            l3_height_cm: 172.0,
            l3_weight_kg: 74.0,
            l3_sex: PatientSex::Male,
            liver_use_direct_pdff: false,
            liver_direct_pdff: 6.5,
            liver_ip: 200.0,
            liver_op: 170.0,
            liver_use_direct_r2: false,
            liver_direct_r2: 45.0,
            liver_echoes: vec![(1.2, 420.0), (2.4, 370.0), (3.6, 326.0), (4.8, 287.0)],
            liver_field: FieldStrength::Tesla1_5,
            emphysema_result: None,
            emphysema_status: None,
            genant_level: "T12".into(),
            genant_ant: 22.0,
            genant_mid: 23.0,
            genant_post: 26.0,
            genant_ref_post: 27.0,
            genant_use_ref: false,
            aortic_station: AorticStation::MidAscending,
            aortic_max_mm: 34.0,
            aortic_min_mm: 32.0,
            node_level: CervicalNodeLevel::LevelIIA,
            node_short_mm: 8.5,
            node_long_mm: 15.0,
            np_adenoid_mm: 12.0,
            np_space_mm: 22.0,
            lesion_label: "Target lesion 1".into(),
            lesion_use_direct_vol: false,
            lesion_points: vec![
                LesionTimepoint { date: "2026-01-15".into(), diameter_mm: 10.0, volume_cm3: Some(0.52) },
                LesionTimepoint { date: "2026-07-15".into(), diameter_mm: 13.0, volume_cm3: Some(1.15) },
            ],
            pet_cfg: PetBurdenConfig::default(),
            pet_result: None,
            pet_status: None,
            breast_side: BreastSide::Left,
            breast_clock: 2,
            breast_density: BreastDensity::B,
            breast_bpe: BreastBpe::Mild,
            breast_dist_nipple: 35.0,
            breast_dist_skin: 12.0,
            breast_dist_pec: 18.0,
            breast_samples: vec![
                KineticSample { time_min: 0.0, signal: 100.0 },
                KineticSample { time_min: 1.5, signal: 240.0 },
                KineticSample { time_min: 3.0, signal: 230.0 },
                KineticSample { time_min: 4.5, signal: 215.0 },
                KineticSample { time_min: 6.0, signal: 200.0 },
            ],
            nm_study: NucMedStudy::Renogram,
            nm_reno_l_uptake: 4800.0,
            nm_reno_r_uptake: 5200.0,
            nm_reno_l_tmax: 4.5,
            nm_reno_r_tmax: 4.0,
            nm_reno_l_thalf: 7.5,
            nm_reno_r_thalf: 8.0,
            nm_ge_ant: [1000.0, 620.0, 340.0, 50.0],
            nm_ge_post: [1000.0, 620.0, 340.0, 50.0],
            nm_hida_gb_pre: 1500.0,
            nm_hida_bg_pre: 200.0,
            nm_hida_gb_post: 650.0,
            nm_hida_bg_post: 200.0,
            nm_dmsa_l_ant: 5000.0,
            nm_dmsa_l_post: 5200.0,
            nm_dmsa_r_ant: 5100.0,
            nm_dmsa_r_post: 5000.0,
            nm_raiu_neck: 2400.0,
            nm_raiu_thigh: 150.0,
            nm_raiu_std: 10150.0,
            nm_raiu_bg: 150.0,
            nm_para_early: [1300.0, 1100.0, 100.0],
            nm_para_delayed: [820.0, 500.0, 100.0],
            nm_para_delay_h: 2.0,
            nm_sal_parotid_l: [1100.0, 480.0],
            nm_sal_parotid_r: [1150.0, 500.0],
            nm_sal_submand_l: [920.0, 460.0],
            nm_sal_submand_r: [900.0, 450.0],
            nm_sal_bg: 100.0,
            mrq_mode: MrQuantMode::DwiIvim,
            mrq_dwi: vec![
                DwiSample { b_value: 0.0, signal: 1000.0 },
                DwiSample { b_value: 50.0, signal: 840.0 },
                DwiSample { b_value: 200.0, signal: 660.0 },
                DwiSample { b_value: 500.0, signal: 485.0 },
                DwiSample { b_value: 800.0, signal: 360.0 },
                DwiSample { b_value: 1000.0, signal: 295.0 },
            ],
            mrq_l1: 1.65,
            mrq_l2: 0.45,
            mrq_l3: 0.40,
            mrq_lesion_cbv: 6.5,
            mrq_ref_cbv: 3.0,
            mrq_lesion_cbf: 95.0,
            mrq_ref_cbf: 50.0,
            mrq_mtt_s: 4.2,
            mrq_tmax_s: 3.0,
            mrq_tofts_t0: 0.20,
            mrq_tofts_hct: 0.42,
            mrq_tofts: vec![
                ToftsSample { time_min: 0.0, conc_mm: 0.0 },
                ToftsSample { time_min: 0.25, conc_mm: 0.14 },
                ToftsSample { time_min: 0.40, conc_mm: 0.48 },
                ToftsSample { time_min: 0.60, conc_mm: 0.56 },
                ToftsSample { time_min: 1.00, conc_mm: 0.62 },
                ToftsSample { time_min: 1.50, conc_mm: 0.61 },
                ToftsSample { time_min: 2.00, conc_mm: 0.57 },
                ToftsSample { time_min: 3.00, conc_mm: 0.48 },
            ],
            ell_label: "Prostate".into(),
            ell_d1: 42.0,
            ell_d2: 36.0,
            ell_d3: 38.0,
            ell_use_psa: false,
            ell_psa: 4.5,
            ctr_cardiac: 132.0,
            ctr_thoracic: 288.0,
            ortho_r_femur: 430.0,
            ortho_r_tibia: 360.0,
            ortho_l_femur: 432.0,
            ortho_l_tibia: 360.0,
            ortho_hka_side: "Right".into(),
            ortho_hka_deg: 179.0,
            ortho_bohler_side: "Right".into(),
            ortho_bohler_deg: 30.0,
            cac_lm: 0.0,
            cac_lad: 0.0,
            cac_lcx: 0.0,
            cac_rca: 0.0,
            qca_vessel: "Proximal LAD".into(),
            qca_prox_rvd: 3.2,
            qca_dist_rvd: 2.8,
            qca_mld: 1.1,
            qca_len: 14.0,
            qca_use_bif: false,
            qca_bif_deg: 55.0,
            pet_suv_norm: SuvNormalization::BodyWeight,
            pet_sex: PatientSexForLbm::Male,
            pet_weight_kg: 75.0,
            pet_height_cm: 174.0,
            pet_glucose_mg_dl: 100.0,
            breast_enh_thresh_pct: 50.0,
            breast_dce_map: None,
            breast_dce_tex: None,
            breast_dce_status: None,
            pirads: PiRadsInput::default(),
            lung_nodule: LungNoduleInput::default(),
            mammo_mask_est: None,
            mammo_mask_tex: None,
            mammo_mask_status: None,
            nm_gm_flip_post: true,
            nm_gm_tex: None,
            nm_gm_status: None,
            mr_perf_tex: None,
            mr_perf_status: None,
            couinaud_caudate: false,
            couinaud_above_portal: true,
            couinaud_left_mhv: false,
            couinaud_lat_lhv: false,
            couinaud_post_rhv: false,
            couinaud_selected: CouinaudSegment::SegVIII,
            couinaud_diam_mm: 18.0,
            couinaud_desc: String::new(),
            couinaud_lirads: LiRadsCategory::NotApplicable,
            couinaud_lesions: Vec::new(),
            dental_fdi: 46,
            dental_ridge_mm: 13.5,
            dental_width_mm: 7.5,
            dental_imp_len_mm: 10.0,
            dental_imp_diam_mm: 4.2,
            dental_arch_radius_mm: 32.0,
            dental_slab_mm: 18.0,
            dental_arch_pos: 0.5,
            dental_mar: true,
            dental_opg_tex: None,
            dental_xs_tex: None,
            dental_status: None,
            de_mode: crate::imaging::dual_energy::SpectralMapMode::VirtualMonoenergetic,
            de_cfg: crate::imaging::dual_energy::DualEnergyConfig::default(),
            de_low_series: None,
            de_high_series: None,
            de_tex: None,
            de_last_result: None,
            de_status: None,
        }
    }
}

fn flag_color(ui: &egui::Ui, flag: ClinicalFlag) -> egui::Color32 {
    match flag {
        ClinicalFlag::Normal => theme::ok_color(ui),
        ClinicalFlag::Borderline => theme::warn_color(ui),
        ClinicalFlag::Abnormal => theme::error_color(ui),
    }
}

impl ViewerApp {
    pub(crate) fn draw_guided_modal(&mut self, ctx: &egui::Context) {
        if !self.guided.open {
            return;
        }
        let mut open = self.guided.open;
        let mut summary_to_copy: Option<String> = None;
        let mut summary_to_report: Option<String> = None;
        let mut run_l3_slice = false;
        let mut run_emphysema = false;
        let mut run_pet_burden = false;
        let mut pull_cpr_aorta = false;
        let mut run_breast_dce_map = false;
        let mut run_mammo_mask = false;
        let mut run_nm_geomean = false;
        let mut run_mr_perf_map = false;
        let mut run_dental_opg = false;
        let mut run_dual_energy = false;

        let es = self.lang == crate::i18n::Lang::Es;

        egui::Window::new(l("Guided Clinical Measurements", "Mediciones clínicas guiadas"))
            .open(&mut open)
            .resizable(true)
            .default_width(780.0)
            .default_height(540.0)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(l(
                        "Reference calculators from published medical literature (for teaching, research, and second opinions — not certified for primary diagnosis).",
                        "Calculadoras de referencia basadas en literatura médica publicada (para docencia, investigación y segundas opiniones; no certificadas para diagnóstico primario).",
                    ))
                    .small()
                    .color(theme::dim_text(ui)),
                );
                ui.separator();

                ui.horizontal_top(|ui| {
                    // Left selector column (scrollable across all 23 calculators)
                    egui::ScrollArea::vertical()
                        .id_salt("guided_tabs_scroll")
                        .max_height(460.0)
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.set_min_width(186.0);
                                for tab in GuidedToolTab::ALL {
                                    let selected = self.guided.tab == tab;
                                    if ui.selectable_label(selected, tab.label()).clicked() {
                                        self.guided.tab = tab;
                                    }
                                }
                            });
                        });

                    ui.separator();

                    // Right content column
                    egui::ScrollArea::vertical().id_salt("guided_content_scroll").show(ui, |ui| {
                        ui.set_min_width(520.0);
                        let summary = match self.guided.tab {
                            GuidedToolTab::Mrpi => self.draw_guided_mrpi(ui, es),
                            GuidedToolTab::EvansCallosal => self.draw_guided_evans(ui, es),
                            GuidedToolTab::L3BodyComp => self.draw_guided_l3(ui, es, &mut run_l3_slice),
                            GuidedToolTab::LiverMr => self.draw_guided_liver(ui, es),
                            GuidedToolTab::Emphysema => self.draw_guided_emphysema(ui, es, &mut run_emphysema),
                            GuidedToolTab::Genant => self.draw_guided_genant(ui, es),
                            GuidedToolTab::AorticCpr => self.draw_guided_aorta(ui, es, &mut pull_cpr_aorta),
                            GuidedToolTab::CervicalNodes => self.draw_guided_cervical(ui, es),
                            GuidedToolTab::Nasopharynx => self.draw_guided_nasopharynx(ui, es),
                            GuidedToolTab::LesionFollowUp => self.draw_guided_lesion_followup(ui, es),
                            GuidedToolTab::PetBurden => self.draw_guided_pet_burden(ui, es, &mut run_pet_burden),
                            GuidedToolTab::BreastMr => self.draw_guided_breast_mr(ui, es, &mut run_breast_dce_map, &mut run_mammo_mask),
                            GuidedToolTab::NuclearMed => self.draw_guided_nuclear_med(ui, es, &mut run_nm_geomean),
                            GuidedToolTab::MrQuant => self.draw_guided_mr_quant(ui, es, &mut run_mr_perf_map),
                            GuidedToolTab::EllipsoidCtr => self.draw_guided_ellipsoid_ctr(ui, es),
                            GuidedToolTab::OrthoSuite => self.draw_guided_ortho(ui, es),
                            GuidedToolTab::CoronaryCalcium => self.draw_guided_coronary_calcium(ui, es),
                            GuidedToolTab::CathLabQca => self.draw_guided_qca(ui, es),
                            GuidedToolTab::PiRads => self.draw_guided_pirads(ui, es),
                            GuidedToolTab::LungNodule => self.draw_guided_lung_nodule(ui, es),
                            GuidedToolTab::CouinaudLiver => self.draw_guided_couinaud(ui, es),
                            GuidedToolTab::DentalCbct => self.draw_guided_dental(ui, es, &mut run_dental_opg),
                            GuidedToolTab::DualEnergy => self.draw_guided_dual_energy(ui, &mut run_dual_energy),
                        };

                        if let Some(text) = summary {
                            ui.add_space(10.0);
                            ui.separator();
                            ui.horizontal(|ui| {
                                if ui.button(l("Copy Summary", "Copiar resumen")).clicked() {
                                    summary_to_copy = Some(text.clone());
                                }
                                if ui.button(l("Insert into Report", "Insertar en informe")).clicked() {
                                    summary_to_report = Some(text);
                                }
                            });
                        }
                    });
                });
            });

        self.guided.open = open;

        if run_l3_slice {
            self.extract_l3_from_active_viewport();
        }
        if run_emphysema {
            self.run_emphysema_on_active_volume();
        }
        if run_pet_burden {
            self.run_pet_burden_on_active_volume();
        }
        if pull_cpr_aorta {
            self.pull_aortic_diameter_from_cpr();
        }
        if run_breast_dce_map {
            self.compute_active_breast_dce_map(ctx);
        }
        if run_mammo_mask {
            self.compute_active_mammo_density_mask(ctx);
        }
        if run_nm_geomean {
            self.compute_active_nm_geomean(ctx);
        }
        if run_mr_perf_map {
            self.compute_active_mr_perfusion_map(ctx);
        }
        if run_dental_opg {
            self.compute_active_dental_opg(ctx);
        }
        if run_dual_energy {
            self.compute_active_dual_energy(ctx);
        }
        if let Some(text) = summary_to_copy {
            ctx.copy_text(text);
            self.message = Some(l("Guided measurement summary copied to clipboard.", "Resumen de medición guiada copiado al portapapeles.").into());
        }
        if let Some(text) = summary_to_report {
            if !self.report_ed.text.is_empty() && !self.report_ed.text.ends_with('\n') {
                self.report_ed.text.push('\n');
            }
            self.report_ed.text.push_str(&text);
            self.report_ed.text.push('\n');
            self.report_ed.open = true;
            self.message = Some(l("Measurement summary inserted into the Report Editor.", "Resumen insertado en el editor de informes.").into());
        }
    }

    fn draw_guided_mrpi(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l("MRPI & MRPI 2.0 (Parkinsonism)", "MRPI y MRPI 2.0 (Parkinsonismo)"));
        ui.label(egui::RichText::new("Quattrone et al., Radiology 2008; Neurology 2018").small().color(theme::dim_text(ui)));
        ui.add_space(6.0);
        egui::Grid::new("guided_mrpi_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label(l("Pons area (mm²):", "Área de la protuberancia (mm²):"));
            ui.add(egui::DragValue::new(&mut self.guided.pons_mm2).range(10.0..=2000.0).speed(1.0));
            ui.end_row();
            ui.label(l("Midbrain area (mm²):", "Área del mesencéfalo (mm²):"));
            ui.add(egui::DragValue::new(&mut self.guided.midbrain_mm2).range(10.0..=1000.0).speed(1.0));
            ui.end_row();
            ui.label(l("MCP width (mm, mean):", "Ancho PCM (mm, media):"));
            ui.add(egui::DragValue::new(&mut self.guided.mcp_mm).range(1.0..=30.0).speed(0.1));
            ui.end_row();
            ui.label(l("SCP width (mm, mean):", "Ancho PCS (mm, media):"));
            ui.add(egui::DragValue::new(&mut self.guided.scp_mm).range(0.5..=20.0).speed(0.1));
            ui.end_row();
        });
        ui.checkbox(&mut self.guided.use_mrpi_2, l("Include 3rd ventricle / frontal horns (MRPI 2.0)", "Incluir 3.er ventrículo / astas frontales (MRPI 2.0)"));
        if self.guided.use_mrpi_2 {
            egui::Grid::new("guided_mrpi2_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label(l("3rd ventricle max width (mm):", "Ancho máx. 3.er ventrículo (mm):"));
                ui.add(egui::DragValue::new(&mut self.guided.third_vent_mm).range(1.0..=30.0).speed(0.1));
                ui.end_row();
                ui.label(l("Frontal horns max width (mm):", "Ancho máx. astas frontales (mm):"));
                ui.add(egui::DragValue::new(&mut self.guided.mrpi_frontal_horns_mm).range(5.0..=90.0).speed(0.2));
                ui.end_row();
            });
        }
        let res = compute_mrpi(&MrpiInput {
            pons_area_mm2: self.guided.pons_mm2,
            midbrain_area_mm2: self.guided.midbrain_mm2,
            mcp_width_mm: self.guided.mcp_mm,
            scp_width_mm: self.guided.scp_mm,
            third_ventricle_mm: self.guided.use_mrpi_2.then_some(self.guided.third_vent_mm),
            frontal_horns_mm: self.guided.use_mrpi_2.then_some(self.guided.mrpi_frontal_horns_mm),
        })?;
        ui.add_space(8.0);
        ui.label(format!("P/M = {:.2}  |  MCP/SCP = {:.2}  |  MRPI = {:.2}", res.pons_midbrain_ratio, res.mcp_scp_ratio, res.mrpi));
        if let Some(m2) = res.mrpi_2 {
            ui.label(egui::RichText::new(format!("MRPI 2.0 = {m2:.2}")).strong());
        }
        ui.label(egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en }).color(flag_color(ui, res.flag)));
        Some(match res.mrpi_2 {
            Some(m2) => format!("MRPI: {:.2} (P/M {:.2}, MCP/SCP {:.2}), MRPI 2.0: {:.2} — {}", res.mrpi, res.pons_midbrain_ratio, res.mcp_scp_ratio, m2, if es { &res.interpretation_es } else { &res.interpretation_en }),
            None => format!("MRPI: {:.2} (P/M {:.2}, MCP/SCP {:.2}) — {}", res.mrpi, res.pons_midbrain_ratio, res.mcp_scp_ratio, if es { &res.interpretation_es } else { &res.interpretation_en }),
        })
    }

    fn draw_guided_evans(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l("Evans Index & Callosal Angle", "Índice de Evans y ángulo calloso"));
        ui.label(egui::RichText::new("Evans 1942; Ishii et al., AJNR 2008").small().color(theme::dim_text(ui)));
        ui.add_space(6.0);
        egui::Grid::new("guided_evans_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label(l("Frontal horns width (mm):", "Ancho de astas frontales (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.evans_fh_mm).range(5.0..=100.0).speed(0.2));
            ui.end_row();
            ui.label(l("Inner skull diameter (mm):", "Diámetro craneal interno (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.evans_skull_mm).range(50.0..=220.0).speed(0.5));
            ui.end_row();
        });
        ui.checkbox(&mut self.guided.use_callosal, l("Include coronal callosal angle (°)", "Incluir ángulo calloso coronal (°)"));
        if self.guided.use_callosal {
            ui.horizontal(|ui| {
                ui.label(l("Callosal angle (°):", "Ángulo calloso (°):"));
                ui.add(egui::DragValue::new(&mut self.guided.callosal_deg).range(20.0..=170.0).speed(0.5));
            });
        }
        let res = compute_evans_callosal(&EvansInput {
            frontal_horns_mm: self.guided.evans_fh_mm,
            inner_skull_mm: self.guided.evans_skull_mm,
            callosal_angle_deg: self.guided.use_callosal.then_some(self.guided.callosal_deg),
        })?;
        ui.add_space(8.0);
        ui.label(egui::RichText::new(format!("Evans Index = {:.3}", res.evans_index)).strong());
        ui.label(egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en }).color(flag_color(ui, res.flag)));
        Some(match res.callosal_angle_deg {
            Some(a) => format!("Evans Index: {:.3}, Callosal Angle: {:.1}° — {}", res.evans_index, a, if es { &res.interpretation_es } else { &res.interpretation_en }),
            None => format!("Evans Index: {:.3} — {}", res.evans_index, if es { &res.interpretation_es } else { &res.interpretation_en }),
        })
    }

    fn draw_guided_l3(&mut self, ui: &mut egui::Ui, es: bool, run_slice: &mut bool) -> Option<String> {
        ui.heading(l("L3 Body Composition (Sarcopenia & Adiposity)", "Composición corporal L3 (Sarcopenia y adiposidad)"));
        ui.label(egui::RichText::new("Prado et al., Lancet Oncol 2008; Martin et al., JCO 2013").small().color(theme::dim_text(ui)));
        ui.add_space(6.0);
        if ui.button(l("Estimate from Active Axial CT Slice", "Estimar desde corte TC axial activo")).clicked() {
            *run_slice = true;
        }
        ui.add_space(4.0);
        egui::Grid::new("guided_l3_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label(l("Sex:", "Sexo:"));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.guided.l3_sex, PatientSex::Male, l("Male", "Masculino"));
                ui.selectable_value(&mut self.guided.l3_sex, PatientSex::Female, l("Female", "Femenino"));
            });
            ui.end_row();
            ui.label(l("Height (cm):", "Estatura (cm):"));
            ui.add(egui::DragValue::new(&mut self.guided.l3_height_cm).range(100.0..=230.0).speed(0.5));
            ui.end_row();
            ui.label(l("Weight (kg, 0 = omit):", "Peso (kg, 0 = omitir):"));
            ui.add(egui::DragValue::new(&mut self.guided.l3_weight_kg).range(0.0..=250.0).speed(0.5));
            ui.end_row();
            ui.label(l("Skeletal Muscle Area SMA (cm², −29..+150 HU):", "Área músculo esquelético SMA (cm², −29..+150 UH):"));
            ui.add(egui::DragValue::new(&mut self.guided.l3_sma).range(0.0..=400.0).speed(0.5));
            ui.end_row();
            ui.label(l("Mean Muscle Attenuation SMD (HU):", "Atenuación muscular media SMD (UH):"));
            ui.add(egui::DragValue::new(&mut self.guided.l3_smd).range(-30.0..=120.0).speed(0.5));
            ui.end_row();
            ui.label(l("Visceral Adipose VAT (cm², −150..−50 HU):", "Grasa visceral VAT (cm², −150..−50 UH):"));
            ui.add(egui::DragValue::new(&mut self.guided.l3_vat).range(0.0..=800.0).speed(1.0));
            ui.end_row();
            ui.label(l("Subcutaneous Adipose SAT (cm², −190..−30 HU):", "Grasa subcutánea SAT (cm², −190..−30 UH):"));
            ui.add(egui::DragValue::new(&mut self.guided.l3_sat).range(0.0..=1000.0).speed(1.0));
            ui.end_row();
        });
        let res = compute_l3_body_composition(&L3BodyCompInput {
            sma_cm2: self.guided.l3_sma,
            smd_hu: Some(self.guided.l3_smd),
            vat_cm2: self.guided.l3_vat,
            sat_cm2: self.guided.l3_sat,
            imat_cm2: self.guided.l3_imat,
            height_cm: self.guided.l3_height_cm,
            weight_kg: (self.guided.l3_weight_kg > 0.0).then_some(self.guided.l3_weight_kg),
            sex: self.guided.l3_sex,
        })?;
        ui.add_space(8.0);
        ui.label(egui::RichText::new(format!(
            "SMI = {:.1} cm²/m² (cutoff {:.1})  |  SMD = {:.1} HU  |  VAT = {:.1} cm²  |  SAT = {:.1} cm²",
            res.smi_cm2_m2, res.smi_threshold, self.guided.l3_smd, self.guided.l3_vat, self.guided.l3_sat
        )).strong());
        ui.label(egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en }).color(flag_color(ui, res.flag)));
        Some(format!(
            "L3 Body Composition: SMA {:.1} cm², SMI {:.1} cm²/m² (ref ≥ {:.1}), SMD {:.1} HU, VAT {:.1} cm², SAT {:.1} cm² — {}",
            self.guided.l3_sma, res.smi_cm2_m2, res.smi_threshold, self.guided.l3_smd, self.guided.l3_vat, self.guided.l3_sat,
            if es { &res.interpretation_es } else { &res.interpretation_en }
        ))
    }

    fn draw_guided_liver(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l("MR Liver Fat (PDFF) & Iron (R2* / LIC)", "Grasa (PDFF) y hierro hepático (R2* / LIC) en RM"));
        ui.label(egui::RichText::new("Reeder et al., JMRI 2011; Wood et al., Blood 2005").small().color(theme::dim_text(ui)));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(l("Field strength:", "Campo magnético:"));
            ui.selectable_value(&mut self.guided.liver_field, FieldStrength::Tesla1_5, "1.5 T");
            ui.selectable_value(&mut self.guided.liver_field, FieldStrength::Tesla3_0, "3.0 T");
        });
        ui.checkbox(&mut self.guided.liver_use_direct_pdff, l("Direct PDFF map readout (%)", "Lectura directa de mapa PDFF (%)"));
        if self.guided.liver_use_direct_pdff {
            ui.horizontal(|ui| {
                ui.label("PDFF (%):");
                ui.add(egui::DragValue::new(&mut self.guided.liver_direct_pdff).range(0.0..=100.0).speed(0.2));
            });
        } else {
            ui.horizontal(|ui| {
                ui.label(l("In-Phase signal:", "Señal en fase:"));
                ui.add(egui::DragValue::new(&mut self.guided.liver_ip).range(0.0..=50000.0).speed(1.0));
                ui.label(l("Opposed-Phase:", "Fuera de fase:"));
                ui.add(egui::DragValue::new(&mut self.guided.liver_op).range(0.0..=50000.0).speed(1.0));
            });
        }
        ui.separator();
        ui.checkbox(&mut self.guided.liver_use_direct_r2, l("Direct R2* map readout (s⁻¹)", "Lectura directa de mapa R2* (s⁻¹)"));
        if self.guided.liver_use_direct_r2 {
            ui.horizontal(|ui| {
                ui.label("R2* (s⁻¹):");
                ui.add(egui::DragValue::new(&mut self.guided.liver_direct_r2).range(1.0..=2000.0).speed(1.0));
            });
        } else {
            ui.label(l("Multi-echo TE (ms) & liver signal pairs:", "Pares multieco TE (ms) y señal hepática:"));
            for (idx, (te, sig)) in self.guided.liver_echoes.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(format!("#{}", idx + 1));
                    ui.add(egui::DragValue::new(te).prefix("TE ").suffix(" ms").range(0.2..=100.0).speed(0.1));
                    ui.add(egui::DragValue::new(sig).prefix("S ").range(0.1..=50000.0).speed(1.0));
                });
            }
            ui.horizontal(|ui| {
                if ui.small_button(l("+ Add echo", "+ Añadir eco")).clicked() && self.guided.liver_echoes.len() < 12 {
                    let next_te = self.guided.liver_echoes.last().map_or(1.2, |(t, _)| t + 1.2);
                    let next_s = self.guided.liver_echoes.last().map_or(200.0, |(_, s)| (s * 0.85).max(1.0));
                    self.guided.liver_echoes.push((next_te, next_s));
                }
                if self.guided.liver_echoes.len() > 2 && ui.small_button(l("− Remove last", "− Quitar último")).clicked() {
                    self.guided.liver_echoes.pop();
                }
            });
        }

        let res = compute_liver_pdff_iron(&LiverMrInput {
            direct_pdff_pct: self.guided.liver_use_direct_pdff.then_some(self.guided.liver_direct_pdff),
            signal_in_phase: (!self.guided.liver_use_direct_pdff).then_some(self.guided.liver_ip),
            signal_opposed_phase: (!self.guided.liver_use_direct_pdff).then_some(self.guided.liver_op),
            direct_r2_star_s: self.guided.liver_use_direct_r2.then_some(self.guided.liver_direct_r2),
            multi_echo_pairs: if self.guided.liver_use_direct_r2 { Vec::new() } else { self.guided.liver_echoes.clone() },
            field_strength: self.guided.liver_field,
        })?;
        ui.add_space(8.0);
        let mut lines = Vec::new();
        if let Some(pdff) = res.pdff_pct {
            let lbl = if es { res.steatosis_grade_es.as_deref() } else { res.steatosis_grade_en.as_deref() }.unwrap_or("");
            ui.label(egui::RichText::new(format!("PDFF = {pdff:.1}% — {lbl}")).strong());
            lines.push(format!("Liver PDFF: {pdff:.1}% ({lbl})"));
        }
        if let (Some(r2), Some(t2), Some(lic)) = (res.r2_star_s, res.t2_star_ms, res.lic_mg_fe_g) {
            let lbl = if es { res.iron_grade_es.as_deref() } else { res.iron_grade_en.as_deref() }.unwrap_or("");
            ui.label(egui::RichText::new(format!("R2* = {r2:.1} s⁻¹ (T2* = {t2:.1} ms)  |  LIC = {lic:.2} mg Fe/g — {lbl}")).color(flag_color(ui, res.flag)));
            lines.push(format!("Liver Iron: R2* {r2:.1} s⁻¹, T2* {t2:.1} ms, LIC {lic:.2} mg Fe/g ({lbl})"));
        }
        Some(lines.join("\n"))
    }

    fn draw_guided_emphysema(&mut self, ui: &mut egui::Ui, es: bool, run_now: &mut bool) -> Option<String> {
        ui.heading(l("CT Emphysema Quantification (Whole-Lung & Per-Lobe)", "Cuantificación de enfisema en TC (pulmón total y por lóbulo)"));
        ui.label(egui::RichText::new("Gevenois et al., Radiology 1996; COPDGene (LAA-950%, Perc15)").small().color(theme::dim_text(ui)));
        ui.add_space(6.0);
        if ui.button(l("Quantify Emphysema on Active 3D CT Volume", "Cuantificar enfisema en volumen TC 3D activo")).clicked() {
            *run_now = true;
        }
        if let Some(msg) = &self.guided.emphysema_status {
            ui.label(egui::RichText::new(msg).small().color(theme::dim_text(ui)));
        }
        let res = self.guided.emphysema_result.as_ref()?;
        ui.add_space(8.0);
        ui.label(egui::RichText::new(format!(
            "Whole Lung: {:.2} L  |  LAA-950 = {:.1}%  |  LAA-910 = {:.1}%  |  Perc15 = {:.0} HU  |  MLD = {:.0} HU",
            res.whole_lung.volume_ml / 1000.0,
            res.whole_lung.laa_950_pct,
            res.whole_lung.laa_910_pct,
            res.whole_lung.perc15_hu,
            res.whole_lung.mean_hu
        )).strong());
        ui.label(egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en }).color(flag_color(ui, res.flag)));
        ui.add_space(6.0);
        egui::Grid::new("guided_emph_grid").striped(true).num_columns(5).spacing([12.0, 4.0]).show(ui, |ui| {
            ui.strong(l("Region", "Región"));
            ui.strong(l("Vol (mL)", "Vol (mL)"));
            ui.strong("LAA-950");
            ui.strong("Perc15");
            ui.strong("MLD");
            ui.end_row();
            for r in &res.regions {
                ui.label(&r.name);
                ui.label(format!("{:.0}", r.volume_ml));
                ui.label(format!("{:.1}%", r.laa_950_pct));
                ui.label(format!("{:.0} HU", r.perc15_hu));
                ui.label(format!("{:.0} HU", r.mean_hu));
                ui.end_row();
            }
        });
        let mut lines = vec![format!(
            "CT Emphysema (Whole Lung {:.2} L): LAA-950 {:.1}%, Perc15 {:.0} HU, MLD {:.0} HU — {}",
            res.whole_lung.volume_ml / 1000.0,
            res.whole_lung.laa_950_pct,
            res.whole_lung.perc15_hu,
            res.whole_lung.mean_hu,
            if es { &res.interpretation_es } else { &res.interpretation_en }
        )];
        for r in &res.regions {
            lines.push(format!("  - {}: {:.0} mL, LAA-950 {:.1}%, Perc15 {:.0} HU", r.name, r.volume_ml, r.laa_950_pct, r.perc15_hu));
        }
        Some(lines.join("\n"))
    }

    fn draw_guided_genant(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l("Genant Vertebral Fracture Grading", "Clasificación de Genant de fracturas vertebrales"));
        ui.label(egui::RichText::new("Genant et al., J Bone Miner Res 1993").small().color(theme::dim_text(ui)));
        ui.add_space(6.0);
        egui::Grid::new("guided_genant_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label(l("Vertebral level:", "Nivel vertebral:"));
            ui.add(egui::TextEdit::singleline(&mut self.guided.genant_level).desired_width(80.0));
            ui.end_row();
            ui.label(l("Anterior height Ha (mm):", "Altura anterior Ha (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.genant_ant).range(1.0..=60.0).speed(0.2));
            ui.end_row();
            ui.label(l("Middle height Hm (mm):", "Altura media Hm (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.genant_mid).range(1.0..=60.0).speed(0.2));
            ui.end_row();
            ui.label(l("Posterior height Hp (mm):", "Altura posterior Hp (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.genant_post).range(1.0..=60.0).speed(0.2));
            ui.end_row();
        });
        ui.checkbox(&mut self.guided.genant_use_ref, l("Compare against adjacent normal posterior height (crush check)", "Comparar con altura posterior adyacente normal (aplastamiento)"));
        if self.guided.genant_use_ref {
            ui.horizontal(|ui| {
                ui.label(l("Adjacent posterior height (mm):", "Altura posterior adyacente (mm):"));
                ui.add(egui::DragValue::new(&mut self.guided.genant_ref_post).range(1.0..=60.0).speed(0.2));
            });
        }
        let res = compute_genant_grade(&GenantInput {
            anterior_mm: self.guided.genant_ant,
            middle_mm: self.guided.genant_mid,
            posterior_mm: self.guided.genant_post,
            reference_posterior_mm: self.guided.genant_use_ref.then_some(self.guided.genant_ref_post),
        })?;
        ui.add_space(8.0);
        ui.label(egui::RichText::new(format!(
            "{} — Grade {} (max height loss {:.1}%)",
            self.guided.genant_level.trim(), res.grade, res.max_loss_pct
        )).strong());
        ui.label(egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en }).color(flag_color(ui, res.flag)));
        Some(format!(
            "{} (Ha {:.1} / Hm {:.1} / Hp {:.1} mm): {} ({:.1}% height loss)",
            self.guided.genant_level.trim(), self.guided.genant_ant, self.guided.genant_mid, self.guided.genant_post,
            if es { &res.interpretation_es } else { &res.interpretation_en }, res.max_loss_pct
        ))
    }

    fn draw_guided_aorta(&mut self, ui: &mut egui::Ui, es: bool, pull_cpr: &mut bool) -> Option<String> {
        ui.heading(l("Aortic Diameters Perpendicular to Centre Line", "Diámetros aórticos perpendiculares a la línea central"));
        ui.label(egui::RichText::new("ACC/AHA 2022 Aortic Disease Guidelines").small().color(theme::dim_text(ui)));
        ui.add_space(6.0);
        if ui.button(l("Import Current Curved MPR Cross-Section", "Importar corte transversal de MPR curvo actual")).clicked() {
            *pull_cpr = true;
        }
        ui.add_space(4.0);
        egui::Grid::new("guided_aorta_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label(l("Aortic station:", "Estación aórtica:"));
            let cur_lbl = self.guided.aortic_station.label();
            egui::ComboBox::from_id_salt("guided_aortic_station")
                .selected_text(if es { cur_lbl.1 } else { cur_lbl.0 })
                .show_ui(ui, |ui| {
                    for st in AorticStation::ALL {
                        let lbl = st.label();
                        ui.selectable_value(&mut self.guided.aortic_station, st, if es { lbl.1 } else { lbl.0 });
                    }
                });
            ui.end_row();
            ui.label(l("Maximum orthogonal diameter (mm):", "Diámetro ortogonal máximo (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.aortic_max_mm).range(5.0..=140.0).speed(0.2));
            ui.end_row();
            ui.label(l("Minimum orthogonal diameter (mm):", "Diámetro ortogonal mínimo (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.aortic_min_mm).range(5.0..=140.0).speed(0.2));
            ui.end_row();
        });
        let res = assess_aortic_station(self.guided.aortic_station, self.guided.aortic_max_mm, self.guided.aortic_min_mm)?;
        let st_lbl = res.station.label();
        ui.add_space(8.0);
        ui.label(egui::RichText::new(format!(
            "{}: {:.1} × {:.1} mm (equiv {:.1} mm, area {:.0} mm²)",
            if es { st_lbl.1 } else { st_lbl.0 }, res.max_diam_mm, res.min_diam_mm, res.equiv_diam_mm, res.area_mm2
        )).strong());
        ui.label(egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en }).color(flag_color(ui, res.flag)));
        Some(format!(
            "{}: {:.1} × {:.1} mm (area {:.0} mm²) — {}",
            if es { st_lbl.1 } else { st_lbl.0 }, res.max_diam_mm, res.min_diam_mm, res.area_mm2,
            if es { &res.interpretation_es } else { &res.interpretation_en }
        ))
    }

    fn draw_guided_cervical(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l("Cervical Lymph-Node Levels (I–VII)", "Niveles ganglionares cervicales (I–VII)"));
        ui.label(egui::RichText::new("Som et al., AJR 2000; RECIST 1.1").small().color(theme::dim_text(ui)));
        ui.add_space(6.0);
        egui::Grid::new("guided_node_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label(l("Nodal level:", "Nivel ganglionar:"));
            let (c, en_n, es_n) = self.guided.node_level.code_and_name();
            egui::ComboBox::from_id_salt("guided_node_level")
                .selected_text(format!("{c} — {}", if es { es_n } else { en_n }))
                .show_ui(ui, |ui| {
                    for lv in CervicalNodeLevel::ALL {
                        let (lc, le, ls) = lv.code_and_name();
                        ui.selectable_value(&mut self.guided.node_level, lv, format!("{lc} — {}", if es { ls } else { le }));
                    }
                });
            ui.end_row();
            ui.label(l("Short-axis diameter (mm):", "Diámetro en eje corto (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.node_short_mm).range(1.0..=80.0).speed(0.2));
            ui.end_row();
            ui.label(l("Long-axis diameter (mm):", "Diámetro en eje largo (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.node_long_mm).range(1.0..=100.0).speed(0.2));
            ui.end_row();
        });
        ui.add_space(4.0);
        ui.label(egui::RichText::new(self.guided.node_level.boundaries_en()).small().color(theme::dim_text(ui)));
        let res = classify_cervical_node(self.guided.node_level, self.guided.node_short_mm, Some(self.guided.node_long_mm))?;
        let (code, en_n, es_n) = res.level.code_and_name();
        ui.add_space(6.0);
        ui.label(egui::RichText::new(format!(
            "Level {code} ({}) — Short axis {:.1} mm (S/L = {:.2})",
            if es { es_n } else { en_n }, res.short_axis_mm, res.short_long_ratio.unwrap_or(0.0)
        )).strong());
        ui.label(egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en }).color(flag_color(ui, res.flag)));
        Some(format!(
            "Cervical lymph node Level {code} ({}): {:.1} × {:.1} mm — {}",
            if es { es_n } else { en_n }, res.short_axis_mm, self.guided.node_long_mm,
            if es { &res.interpretation_es } else { &res.interpretation_en }
        ))
    }

    fn draw_guided_nasopharynx(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l("Nasopharynx Cephalometry (A/N Ratio)", "Cefalometría nasofaríngea (Índice A/N)"));
        ui.label(egui::RichText::new("Fujioka et al., AJR 1979").small().color(theme::dim_text(ui)));
        ui.add_space(6.0);
        egui::Grid::new("guided_np_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label(l("Adenoid thickness A (mm):", "Grosor adenoideo A (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.np_adenoid_mm).range(1.0..=50.0).speed(0.2));
            ui.end_row();
            ui.label(l("Nasopharyngeal space N (mm):", "Espacio nasofaríngeo N (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.np_space_mm).range(5.0..=60.0).speed(0.2));
            ui.end_row();
        });
        let res = compute_nasopharynx_an(self.guided.np_adenoid_mm, self.guided.np_space_mm)?;
        ui.add_space(8.0);
        ui.label(egui::RichText::new(format!("A/N Ratio = {:.2}", res.an_ratio)).strong());
        ui.label(egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en }).color(flag_color(ui, res.flag)));
        Some(format!(
            "Nasopharynx A/N Ratio: {:.2} (A = {:.1} mm, N = {:.1} mm) — {}",
            res.an_ratio, res.adenoid_mm, res.nasopharynx_mm,
            if es { &res.interpretation_es } else { &res.interpretation_en }
        ))
    }

    fn draw_guided_lesion_followup(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l("Longitudinal Lesion Follow-Up & Doubling Time", "Seguimiento lesional longitudinal y tiempo de duplicación"));
        ui.label(
            egui::RichText::new("Schwartz 1961 (VDT) · Fleischner / BTS (< 400 d / 400–600 d / > 600 d) · RECIST 1.1")
                .small()
                .color(theme::dim_text(ui)),
        );
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.label(l("Lesion label:", "Etiqueta de lesión:"));
            ui.add(egui::TextEdit::singleline(&mut self.guided.lesion_label).desired_width(180.0));
            ui.checkbox(
                &mut self.guided.lesion_use_direct_vol,
                l("Enter 3D volume (cm³)", "Ingresar volumen 3D (cm³)"),
            );
        });

        // 1-click button to pull study dates directly from open viewports (e.g. side-by-side comparison!)
        let open_dates: Vec<String> = {
            let mut ds = Vec::new();
            let count = self.tiling.cell_count();
            for vp_i in 0..count {
                if let Some((si, _)) = self.viewports.get(vp_i).and_then(|v| v.selected)
                    && let Some(st) = self.study_at(si)
                {
                    let d = crate::dicom_index::format_date(&st.date);
                    if !d.is_empty() && !ds.contains(&d) {
                        ds.push(d);
                    }
                }
            }
            ds.sort();
            ds
        };
        if !open_dates.is_empty() {
            ui.add_space(2.0);
            if ui
                .small_button(l("Use open study dates", "Usar fechas de estudios abiertos"))
                .clicked()
            {
                if open_dates.len() >= 2 && self.guided.lesion_points.len() >= 2 {
                    self.guided.lesion_points[0].date = open_dates[0].clone();
                    if let Some(last) = self.guided.lesion_points.last_mut() {
                        last.date = open_dates[open_dates.len() - 1].clone();
                    }
                } else if let Some(last) = self.guided.lesion_points.last_mut() {
                    last.date = open_dates[0].clone();
                }
            }
        }

        ui.add_space(6.0);
        let use_vol = self.guided.lesion_use_direct_vol;
        let mut remove_idx: Option<usize> = None;
        egui::Grid::new("guided_lesion_grid")
            .num_columns(if use_vol { 5 } else { 4 })
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                ui.label(egui::RichText::new("#").small().strong());
                ui.label(egui::RichText::new(l("Date (YYYY-MM-DD)", "Fecha (AAAA-MM-DD)")).small().strong());
                ui.label(egui::RichText::new(l("Diameter (mm)", "Diámetro (mm)")).small().strong());
                if use_vol {
                    ui.label(egui::RichText::new(l("Volume (cm³)", "Volumen (cm³)")).small().strong());
                }
                ui.label("");
                ui.end_row();

                let n_pts = self.guided.lesion_points.len();
                for (i, tp) in self.guided.lesion_points.iter_mut().enumerate() {
                    ui.label(format!("{}", i + 1));
                    ui.add(egui::TextEdit::singleline(&mut tp.date).desired_width(105.0));
                    ui.add(egui::DragValue::new(&mut tp.diameter_mm).range(0.0..=300.0).speed(0.2));
                    if use_vol {
                        let mut v = tp.volume_cm3.unwrap_or_else(|| tp.effective_volume_cm3());
                        if ui
                            .add(egui::DragValue::new(&mut v).range(0.0..=5000.0).speed(0.05).max_decimals(2))
                            .changed()
                        {
                            tp.volume_cm3 = Some(v);
                        }
                    }
                    if n_pts > 2 && ui.small_button("×").clicked() {
                        remove_idx = Some(i);
                    }
                    ui.end_row();
                }
            });
        if let Some(i) = remove_idx {
            self.guided.lesion_points.remove(i);
        }
        ui.add_space(4.0);
        if self.guided.lesion_points.len() < 10
            && ui.small_button(l("+ Add timepoint", "+ Agregar control")).clicked()
        {
            let next_d = self.guided.lesion_points.last().map_or(10.0, |p| p.diameter_mm);
            self.guided.lesion_points.push(LesionTimepoint {
                date: "2026-12-01".into(),
                diameter_mm: next_d,
                volume_cm3: None,
            });
        }

        // Prepare effective inputs (clear direct volume if user unchecked direct-volume mode)
        let effective_pts: Vec<LesionTimepoint> = self
            .guided
            .lesion_points
            .iter()
            .map(|p| LesionTimepoint {
                date: p.date.clone(),
                diameter_mm: p.diameter_mm,
                volume_cm3: if use_vol { p.volume_cm3 } else { None },
            })
            .collect();

        let Some(res) = compute_lesion_followup(&self.guided.lesion_label, &effective_pts) else {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(l(
                    "Enter at least two valid, distinct dates (YYYY-MM-DD).",
                    "Ingrese al menos dos fechas válidas y distintas (AAAA-MM-DD).",
                ))
                .color(theme::warn_color(ui)),
            );
            return None;
        };

        let (rec_code, rec_en, rec_es) = res.recist.code_and_label();
        let vdt_str = match res.vdt_days {
            Some(v) if v > 0.0 => format!("{v:.0} d"),
            Some(v) => format!("−{:.0} d ({})", -v, l("halving", "reducción a la mitad")),
            None => l("Stable", "Estable").to_string(),
        };

        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(format!(
                "{} ({} → {}, {} d): {:.1} mm → {:.1} mm ({:+.1}% vs baseline, {:+.1}% / {:+.1} mm vs nadir {:.1} mm)",
                res.lesion_label,
                res.baseline_date,
                res.current_date,
                res.interval_days,
                res.baseline_diam_mm,
                res.current_diam_mm,
                res.diam_change_vs_baseline_pct,
                res.diam_change_vs_nadir_pct,
                res.diam_change_vs_nadir_mm,
                res.nadir_diam_mm,
            ))
            .strong(),
        );
        ui.label(format!(
            "{}: {:.2} cm³ → {:.2} cm³ ({:+.1}%)  ·  VDT: {}  ·  RECIST 1.1: {} ({})",
            l("Volume", "Volumen"),
            res.baseline_vol_cm3,
            res.current_vol_cm3,
            res.vol_change_pct,
            vdt_str,
            rec_code,
            if es { rec_es } else { rec_en },
        ));
        ui.label(
            egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en })
                .color(flag_color(ui, res.flag)),
        );

        Some(format!(
            "{} ({} → {}, {} d): {:.1} mm → {:.1} mm ({:+.1}%); volume {:.2} → {:.2} cm³ ({:+.1}%, VDT {}); RECIST 1.1: {} ({}) — {}",
            res.lesion_label,
            res.baseline_date,
            res.current_date,
            res.interval_days,
            res.baseline_diam_mm,
            res.current_diam_mm,
            res.diam_change_vs_baseline_pct,
            res.baseline_vol_cm3,
            res.current_vol_cm3,
            res.vol_change_pct,
            vdt_str,
            rec_code,
            if es { rec_es } else { rec_en },
            if es { &res.interpretation_es } else { &res.interpretation_en },
        ))
    }

    fn draw_guided_pet_burden(&mut self, ui: &mut egui::Ui, es: bool, run_pet: &mut bool) -> Option<String> {
        ui.heading(l("PET Tumour Burden (MTV / TLG)", "Carga tumoral PET (MTV / TLG)"));
        ui.label(
            egui::RichText::new("PERCIST 1.0 (Wahl 2009); EANM FDG (Boellaard 2015); PSMA-TV (Seifert/Gafita 2020)")
                .small()
                .color(theme::dim_text(ui)),
        );
        ui.add_space(6.0);

        egui::Grid::new("guided_pet_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label(l("Radiotracer:", "Radiotrazador:"));
            ui.horizontal(|ui| {
                for tracer in PetTracer::ALL {
                    let selected = self.guided.pet_cfg.tracer == tracer;
                    if ui.selectable_label(selected, tracer.code()).clicked() && !selected {
                        self.guided.pet_cfg.tracer = tracer;
                        self.guided.pet_cfg.fixed_suv = tracer.default_fixed_suv();
                    }
                }
            });
            ui.end_row();

            ui.label(l("Threshold mode:", "Modo de umbral:"));
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.guided.pet_cfg.mode,
                    PetThresholdMode::FixedSuv,
                    l("Fixed SUV", "SUV fijo"),
                );
                ui.selectable_value(
                    &mut self.guided.pet_cfg.mode,
                    PetThresholdMode::LiverPercist,
                    l("PERCIST Liver", "Hígado PERCIST"),
                );
                ui.selectable_value(
                    &mut self.guided.pet_cfg.mode,
                    PetThresholdMode::RelativeMaxPct,
                    l("% SUVmax", "% SUVmáx"),
                );
            });
            ui.end_row();

            match self.guided.pet_cfg.mode {
                PetThresholdMode::FixedSuv => {
                    ui.label(l("Fixed SUV threshold:", "Umbral de SUV fijo:"));
                    ui.add(
                        egui::DragValue::new(&mut self.guided.pet_cfg.fixed_suv)
                            .range(0.5..=50.0)
                            .speed(0.1)
                            .fixed_decimals(1),
                    );
                    ui.end_row();
                }
                PetThresholdMode::LiverPercist => {
                    ui.label(l("Liver mean SUV:", "SUV medio hepático:"));
                    ui.add(
                        egui::DragValue::new(&mut self.guided.pet_cfg.liver_suv_mean)
                            .range(0.5..=15.0)
                            .speed(0.05)
                            .fixed_decimals(2),
                    );
                    ui.end_row();

                    ui.label(l("Liver SUV SD:", "DE de SUV hepático:"));
                    ui.add(
                        egui::DragValue::new(&mut self.guided.pet_cfg.liver_suv_sd)
                            .range(0.0..=5.0)
                            .speed(0.05)
                            .fixed_decimals(2),
                    );
                    ui.end_row();
                }
                PetThresholdMode::RelativeMaxPct => {
                    ui.label(l("Relative % of SUVmax:", "% relativo de SUVmáx:"));
                    ui.add(
                        egui::DragValue::new(&mut self.guided.pet_cfg.relative_pct)
                            .range(10.0..=90.0)
                            .speed(1.0)
                            .suffix("%")
                            .fixed_decimals(0),
                    );
                    ui.end_row();
                }
            }

            ui.label(l("Min lesion volume (mL):", "Volumen mínimo de lesión (mL):"));
            ui.add(
                egui::DragValue::new(&mut self.guided.pet_cfg.min_lesion_ml)
                    .range(0.05..=20.0)
                    .speed(0.05)
                    .fixed_decimals(2),
            );
            ui.end_row();

            ui.label(l("SUV normalization:", "Normalización SUV:"));
            egui::ComboBox::from_id_salt("guided_pet_suv_norm")
                .selected_text(self.guided.pet_suv_norm.short_label())
                .show_ui(ui, |ui| {
                    for mode in SuvNormalization::ALL {
                        ui.selectable_value(&mut self.guided.pet_suv_norm, mode, mode.short_label());
                    }
                });
            ui.end_row();

            match self.guided.pet_suv_norm {
                SuvNormalization::BodyWeight => {}
                SuvNormalization::LeanBodyMassJanmahasatian | SuvNormalization::LeanBodyMassJames => {
                    ui.label(l("Sex / Weight / Height:", "Sexo / Peso / Talla:"));
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.guided.pet_sex, PatientSexForLbm::Male, l("Male", "Hombre"));
                        ui.selectable_value(&mut self.guided.pet_sex, PatientSexForLbm::Female, l("Female", "Mujer"));
                        ui.add(egui::DragValue::new(&mut self.guided.pet_weight_kg).range(20.0..=250.0).speed(0.5).suffix(" kg"));
                        ui.add(egui::DragValue::new(&mut self.guided.pet_height_cm).range(100.0..=230.0).speed(0.5).suffix(" cm"));
                    });
                    ui.end_row();
                }
                SuvNormalization::GlucoseCorrected => {
                    ui.label(l("Blood glucose (mg/dL):", "Glucemia (mg/dL):"));
                    ui.add(
                        egui::DragValue::new(&mut self.guided.pet_glucose_mg_dl)
                            .range(40.0..=400.0)
                            .speed(1.0)
                            .suffix(" mg/dL"),
                    );
                    ui.end_row();
                }
            }
        });

        let mul = suv_normalization_multiplier(
            self.guided.pet_suv_norm,
            self.guided.pet_weight_kg,
            self.guided.pet_height_cm,
            self.guided.pet_sex,
            self.guided.pet_glucose_mg_dl,
        )
        .unwrap_or(1.0);
        self.guided.pet_cfg.suv_multiplier = mul;
        if self.guided.pet_suv_norm != SuvNormalization::BodyWeight {
            ui.label(
                egui::RichText::new(format!(
                    "{} factor = {:.3}× SUVbw",
                    self.guided.pet_suv_norm.unit_code(),
                    mul
                ))
                .small()
                .color(theme::dim_text(ui)),
            );
        }

        ui.add_space(6.0);
        if ui
            .button(l("Analyze active PET 3D volume", "Analizar volumen PET 3D activo"))
            .clicked()
        {
            *run_pet = true;
        }
        if let Some(ref status) = self.guided.pet_status {
            ui.label(egui::RichText::new(status).small().color(theme::dim_text(ui)));
        }

        let res = self.guided.pet_result.as_ref()?;
        let (vol_name, burden_name) = res.tracer.metric_names();
        let unit = if res.suv_calibrated { "SUV" } else { "raw" };

        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(format!(
                "{}  ·  {}: {:.1} mL  ·  {}: {:.1}  ·  {} {}",
                res.tracer.code(),
                vol_name,
                res.total_mtv_ml,
                burden_name,
                res.total_tlg,
                l("Lesions:", "Lesiones:"),
                res.lesion_count,
            ))
            .strong(),
        );
        ui.label(format!(
            "SUVmax: {:.2}  ·  SUVpeak (1 cm³): {:.2}  ·  SUVmean: {:.2} ({})  ·  {} {:.2}",
            res.suv_max,
            res.suv_peak,
            res.suv_mean,
            unit,
            l("Effective threshold:", "Umbral efectivo:"),
            res.threshold_suv,
        ));
        if !res.suv_calibrated {
            ui.label(
                egui::RichText::new(l(
                    "Unscaled activity (no DICOM SUV calibration)",
                    "Actividad sin escalar (sin calibración DICOM SUV)",
                ))
                .small()
                .color(theme::warn_color(ui)),
            );
        }
        ui.label(
            egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en })
                .color(flag_color(ui, res.flag)),
        );

        if !res.lesions.is_empty() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(l("Top lesions (by burden)", "Principales lesiones (por carga)")).strong());
            egui::Grid::new("guided_pet_lesions_grid")
                .striped(true)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    ui.strong(l("Lesion", "Lesión"));
                    ui.strong(l("Vol (mL)", "Vol (mL)"));
                    ui.strong("SUVmax");
                    ui.strong("SUVmean");
                    ui.strong(burden_name);
                    ui.strong(l("Peak (x,y,z)", "Pico (x,y,z)"));
                    ui.end_row();

                    for les in res.lesions.iter().take(15) {
                        ui.label(format!("#{}", les.index));
                        ui.label(format!("{:.2}", les.volume_ml));
                        ui.label(format!("{:.2}", les.suv_max));
                        ui.label(format!("{:.2}", les.suv_mean));
                        ui.label(format!("{:.1}", les.tlg));
                        ui.label(format!("({}, {}, {})", les.max_ijk[0], les.max_ijk[1], les.max_ijk[2]));
                        ui.end_row();
                    }
                });
        }

        Some(format!(
            "{} PET tumour burden (threshold ≥ {:.2} {}): {} lesion(s), {} {:.1} mL, {} {:.1}, SUVmax {:.2}, SUVpeak(1cm³) {:.2}, SUVmean {:.2} — {}",
            res.tracer.code(),
            res.threshold_suv,
            unit,
            res.lesion_count,
            vol_name,
            res.total_mtv_ml,
            burden_name,
            res.total_tlg,
            res.suv_max,
            res.suv_peak,
            res.suv_mean,
            if es { &res.interpretation_es } else { &res.interpretation_en },
        ))
    }

    fn draw_guided_breast_mr(
        &mut self,
        ui: &mut egui::Ui,
        es: bool,
        run_dce_map: &mut bool,
        run_mammo_mask: &mut bool,
    ) -> Option<String> {
        ui.heading(l("Breast MRI Kinetics & Mammogram Density", "Cinética RM mamaria y densidad mamográfica"));
        ui.label(
            egui::RichText::new("Kuhl et al., Radiology 1999; ACR BI-RADS 5th Ed. Atlas; Esserman / Hylton SER")
                .small()
                .color(theme::dim_text(ui)),
        );
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            if ui
                .button(l(
                    "Compute 6-Colour Kinetic Map (Active Dynamic Study)",
                    "Calcular mapa cinético 6 colores (Estudio dinámico activo)",
                ))
                .clicked()
            {
                *run_dce_map = true;
            }
            ui.label(l("Enhancement ≥", "Realce ≥"));
            ui.add(
                egui::DragValue::new(&mut self.guided.breast_enh_thresh_pct)
                    .range(20.0..=200.0)
                    .speed(5.0)
                    .suffix("%")
                    .fixed_decimals(0),
            );
            if ui
                .button(l(
                    "Mammogram Density Mask (Active Image)",
                    "Máscara densidad mamográfica (Imagen activa)",
                ))
                .clicked()
            {
                *run_mammo_mask = true;
            }
        });
        if let Some(ref st) = self.guided.breast_dce_status {
            ui.label(egui::RichText::new(st).small().color(theme::dim_text(ui)));
        }
        if let Some(ref st) = self.guided.mammo_mask_status {
            ui.label(egui::RichText::new(st).small().color(theme::dim_text(ui)));
        }
        if let (Some(est), Some(tex)) = (&self.guided.mammo_mask_est, &self.guided.mammo_mask_tex) {
            ui.horizontal(|ui| {
                ui.image((tex.id(), egui::vec2(120.0, 140.0)));
                ui.vertical(|ui| {
                    ui.strong(est.description(es));
                    ui.label(format!(
                        "{}: {:.1}% ({} / {} px)",
                        l("Fibroglandular area", "Área fibroglandular"),
                        est.dense_percent,
                        est.dense_pixels,
                        est.breast_pixels
                    ));
                    ui.label(
                        egui::RichText::new(l(
                            "Magenta = fibroglandular tissue · Teal = adipose breast tissue",
                            "Magenta = tejido fibroglandular · Verde azulado = tejido adiposo",
                        ))
                        .small()
                        .color(theme::dim_text(ui)),
                    );
                });
            });
            ui.add_space(4.0);
        }
        if let (Some(map), Some(tex)) = (&self.guided.breast_dce_map, &self.guided.breast_dce_tex) {
            let enh = map.enhancing_pixels().max(1) as f32;
            let w_pct = 100.0 * map.washout_pixels as f32 / enh;
            let p_pct = 100.0 * map.plateau_pixels as f32 / enh;
            let s_pct = 100.0 * map.persistent_pixels as f32 / enh;
            ui.horizontal(|ui| {
                let side = 150.0f32;
                let aspect = map.width as f32 / map.height.max(1) as f32;
                let sz = if aspect >= 1.0 {
                    egui::vec2(side, (side / aspect).max(60.0))
                } else {
                    egui::vec2((side * aspect).max(60.0), side)
                };
                ui.image((tex.id(), sz));
                ui.vertical(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(235, 65, 65),
                        format!("■ Washout (Type III): {:.1}% ({} px)", w_pct, map.washout_pixels),
                    );
                    ui.colored_label(
                        egui::Color32::from_rgb(245, 205, 50),
                        format!("■ Plateau (Type II): {:.1}% ({} px)", p_pct, map.plateau_pixels),
                    );
                    ui.colored_label(
                        egui::Color32::from_rgb(65, 165, 245),
                        format!("■ Persistent (Type I): {:.1}% ({} px)", s_pct, map.persistent_pixels),
                    );
                });
            });
            ui.add_space(4.0);
        }
        ui.separator();

        egui::Grid::new("guided_breast_mr_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label(l("Side & clock face:", "Lado y radio horario:"));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.guided.breast_side, BreastSide::Right, BreastSide::Right.label(es));
                ui.selectable_value(&mut self.guided.breast_side, BreastSide::Left, BreastSide::Left.label(es));
                ui.add(
                    egui::DragValue::new(&mut self.guided.breast_clock)
                        .range(1..=12)
                        .speed(0.1),
                );
                ui.label(l("o'clock", "h"));
            });
            ui.end_row();

            ui.label(l("ACR Breast Composition:", "Composición mamaria ACR:"));
            egui::ComboBox::from_id_salt("guided_breast_density")
                .selected_text(self.guided.breast_density.label(es))
                .show_ui(ui, |ui| {
                    for d in BreastDensity::ALL {
                        ui.selectable_value(&mut self.guided.breast_density, d, d.label(es));
                    }
                });
            ui.end_row();

            ui.label(l("Background Enhancement (BPE):", "Realce parenquimatoso basal (BPE):"));
            egui::ComboBox::from_id_salt("guided_breast_bpe")
                .selected_text(self.guided.breast_bpe.label(es))
                .show_ui(ui, |ui| {
                    for b in BreastBpe::ALL {
                        ui.selectable_value(&mut self.guided.breast_bpe, b, b.label(es));
                    }
                });
            ui.end_row();

            ui.label(l("Distance to nipple (mm):", "Distancia al pezón (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.breast_dist_nipple).range(0.0..=250.0).speed(0.5).fixed_decimals(1));
            ui.end_row();

            ui.label(l("Distance to skin (mm):", "Distancia a la piel (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.breast_dist_skin).range(0.0..=200.0).speed(0.5).fixed_decimals(1));
            ui.end_row();

            ui.label(l("Distance to pectoralis (mm):", "Distancia al pectoral (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.breast_dist_pec).range(0.0..=200.0).speed(0.5).fixed_decimals(1));
            ui.end_row();
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.strong(l("DCE Time-Intensity Curve", "Curva tiempo-intensidad DCE"));
            if ui.small_button(l("Add phase", "Añadir fase")).clicked() && self.guided.breast_samples.len() < 10 {
                let next_t = self.guided.breast_samples.last().map(|s| s.time_min + 1.5).unwrap_or(0.0);
                let next_s = self.guided.breast_samples.last().map(|s| s.signal).unwrap_or(100.0);
                self.guided.breast_samples.push(KineticSample { time_min: next_t, signal: next_s });
            }
        });

        let mut remove_idx: Option<usize> = None;
        egui::Grid::new("guided_breast_samples").num_columns(3).spacing([8.0, 4.0]).show(ui, |ui| {
            ui.label(l("Time (min)", "Tiempo (min)"));
            ui.label(l("Signal", "Señal"));
            ui.label("");
            ui.end_row();
            let can_remove = self.guided.breast_samples.len() > 3;
            for (i, sample) in self.guided.breast_samples.iter_mut().enumerate() {
                ui.add(egui::DragValue::new(&mut sample.time_min).range(0.0..=30.0).speed(0.1).fixed_decimals(1));
                ui.add(egui::DragValue::new(&mut sample.signal).range(1.0..=50000.0).speed(2.0).fixed_decimals(1));
                if can_remove && i > 0 && ui.small_button("✕").clicked() {
                    remove_idx = Some(i);
                } else {
                    ui.label("");
                }
                ui.end_row();
            }
        });
        if let Some(idx) = remove_idx {
            self.guided.breast_samples.remove(idx);
        }

        let input = BreastMrInput {
            dist_skin_mm: self.guided.breast_dist_skin,
            dist_pectoralis_mm: self.guided.breast_dist_pec,
            samples: self.guided.breast_samples.clone(),
        };
        let res = compute_breast_mr_kinetics(&input)?;

        // Compact kinetic enhancement curve preview
        ui.add_space(6.0);
        let (plot_rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(460.0), 84.0), egui::Sense::hover());
        let painter = ui.painter_at(plot_rect);
        painter.rect_filled(plot_rect, 4.0, ui.visuals().extreme_bg_color);
        painter.rect_stroke(plot_rect, 4.0, ui.visuals().widgets.noninteractive.bg_stroke, egui::StrokeKind::Inside);

        let pad = egui::vec2(10.0, 10.0);
        let inner = plot_rect.shrink2(pad);
        let t_min = res.enhancement_curve.first().map(|p| p.0).unwrap_or(0.0);
        let t_max = res.enhancement_curve.last().map(|p| p.0).unwrap_or(6.0).max(t_min + 0.5);
        let y_min = res.enhancement_curve.iter().map(|p| p.1).fold(0.0f64, f64::min).min(0.0);
        let y_max = res.enhancement_curve.iter().map(|p| p.1).fold(50.0f64, f64::max).max(y_min + 20.0);
        let to_pos = |t: f64, y: f64| -> egui::Pos2 {
            let fx = ((t - t_min) / (t_max - t_min)).clamp(0.0, 1.0) as f32;
            let fy = ((y - y_min) / (y_max - y_min)).clamp(0.0, 1.0) as f32;
            egui::pos2(inner.left() + fx * inner.width(), inner.bottom() - fy * inner.height())
        };
        let curve_color = flag_color(ui, res.flag);
        let screen_pts: Vec<egui::Pos2> = res.enhancement_curve.iter().map(|&(t, y)| to_pos(t, y)).collect();
        for w in screen_pts.windows(2) {
            painter.line_segment([w[0], w[1]], egui::Stroke::new(2.0, curve_color));
        }
        for p in screen_pts {
            painter.circle_filled(p, 3.0, curve_color);
        }
        painter.text(
            inner.right_top(),
            egui::Align2::RIGHT_TOP,
            format!("{} ({:+.0}%)", res.curve_type.code(), res.delayed_change_pct),
            egui::FontId::proportional(11.0),
            curve_color,
        );

        ui.add_space(6.0);
        let ser_str = res.ser.map(|v| format!("{v:.2}")).unwrap_or_else(|| "—".into());
        ui.label(
            egui::RichText::new(format!(
                "{} {}  ·  {} {}  ·  PEI: {:.0}%  ·  MSI: {:.0}%/min  ·  SER: {}",
                l("Initial phase:", "Fase inicial:"),
                res.initial_phase.label(es),
                l("Curve:", "Curva:"),
                res.curve_type.label(es),
                res.pei_pct,
                res.msi_pct_per_min,
                ser_str,
            ))
            .strong(),
        );
        if res.skin_or_pec_abutment {
            ui.label(
                egui::RichText::new(l(
                    "Abutment alert: ≤ 2 mm from skin or pectoralis",
                    "Alerta de contacto: ≤ 2 mm de piel o pectoral",
                ))
                .small()
                .color(theme::warn_color(ui)),
            );
        }
        ui.label(
            egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en })
                .color(flag_color(ui, res.flag)),
        );

        Some(format!(
            "{} breast ({}:00, ACR {}, BPE {}; nipple {:.1} mm, skin {:.1} mm, pectoralis {:.1} mm): initial {}, {} (PEI {:.0}%, MSI {:.0}%/min, SER {}, delayed {:+.1}%) — {}",
            self.guided.breast_side.label(es),
            self.guided.breast_clock,
            self.guided.breast_density.code(),
            self.guided.breast_bpe.label(es),
            self.guided.breast_dist_nipple,
            self.guided.breast_dist_skin,
            self.guided.breast_dist_pec,
            res.initial_phase.label(es),
            res.curve_type.label(es),
            res.pei_pct,
            res.msi_pct_per_min,
            ser_str,
            res.delayed_change_pct,
            if es { &res.interpretation_es } else { &res.interpretation_en },
        ))
    }

    fn draw_guided_nuclear_med(
        &mut self,
        ui: &mut egui::Ui,
        es: bool,
        run_nm_geomean: &mut bool,
    ) -> Option<String> {
        ui.heading(l("Nuclear Medicine Scintigraphy", "Gammagrafía de medicina nuclear"));
        ui.label(
            egui::RichText::new("SNMMI / EANM Guidelines (Renogram, Tougas Gastric Emptying, HIDA GBEF, DMSA, RAIU)")
                .small()
                .color(theme::dim_text(ui)),
        );
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            if ui
                .button(l(
                    "Synthesize ANT/POST Geometric Mean Image",
                    "Sintetizar imagen de media geométrica ANT/POST",
                ))
                .clicked()
            {
                *run_nm_geomean = true;
            }
            ui.checkbox(
                &mut self.guided.nm_gm_flip_post,
                l("Mirror POST horizontally", "Espejar POST horizontalmente"),
            );
        });
        if let Some(ref st) = self.guided.nm_gm_status {
            ui.label(egui::RichText::new(st).small().color(theme::dim_text(ui)));
        }
        if let Some(ref tex) = self.guided.nm_gm_tex {
            ui.image((tex.id(), egui::vec2(140.0, 140.0)));
        }
        ui.separator();

        ui.horizontal_wrapped(|ui| {
            for study in NucMedStudy::ALL {
                ui.selectable_value(&mut self.guided.nm_study, study, study.label(es));
            }
        });
        ui.separator();

        match self.guided.nm_study {
            NucMedStudy::Renogram => {
                egui::Grid::new("guided_nm_reno_grid").num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label("");
                    ui.strong(l("Left kidney", "Riñón izquierdo"));
                    ui.strong(l("Right kidney", "Riñón derecho"));
                    ui.end_row();

                    ui.label(l("Uptake counts (2–3 min):", "Cuentas captación (2–3 min):"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_reno_l_uptake).range(0.0..=1e7).speed(10.0));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_reno_r_uptake).range(0.0..=1e7).speed(10.0));
                    ui.end_row();

                    ui.label(l("Tmax (min):", "Tmáx (min):"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_reno_l_tmax).range(0.0..=60.0).speed(0.2).fixed_decimals(1));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_reno_r_tmax).range(0.0..=60.0).speed(0.2).fixed_decimals(1));
                    ui.end_row();

                    ui.label(l("Diuretic T1/2 (min):", "T1/2 diurético (min):"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_reno_l_thalf).range(0.0..=120.0).speed(0.5).fixed_decimals(1));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_reno_r_thalf).range(0.0..=120.0).speed(0.5).fixed_decimals(1));
                    ui.end_row();
                });

                let res = compute_renogram(
                    self.guided.nm_reno_l_uptake,
                    self.guided.nm_reno_r_uptake,
                    self.guided.nm_reno_l_tmax,
                    self.guided.nm_reno_r_tmax,
                    self.guided.nm_reno_l_thalf,
                    self.guided.nm_reno_r_thalf,
                )?;
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{}: L {:.1}% / R {:.1}%  ·  L: {}  ·  R: {}",
                        l("Split function", "Función diferencial"),
                        res.left_split_pct,
                        res.right_split_pct,
                        if es { res.left_grade_es } else { res.left_grade_en },
                        if es { res.right_grade_es } else { res.right_grade_en },
                    ))
                    .strong(),
                );
                ui.label(
                    egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en })
                        .color(flag_color(ui, res.flag)),
                );
                Some(if es { res.interpretation_es } else { res.interpretation_en })
            }
            NucMedStudy::GastricEmptying => {
                ui.label(
                    egui::RichText::new(l(
                        "Tc-99m decay-corrected geometric mean √(Ant × Post)",
                        "Media geométrica √(Ant × Post) corregida por decaimiento Tc-99m",
                    ))
                    .small()
                    .color(theme::dim_text(ui)),
                );
                egui::Grid::new("guided_nm_ge_grid").num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.label(l("Timepoint", "Tiempo"));
                    ui.strong(l("Anterior", "Anterior"));
                    ui.strong(l("Posterior", "Posterior"));
                    ui.end_row();

                    for (i, lbl) in ["0 h", "1 h", "2 h", "4 h"].into_iter().enumerate() {
                        ui.label(lbl);
                        ui.add(egui::DragValue::new(&mut self.guided.nm_ge_ant[i]).range(0.0..=1e7).speed(10.0));
                        ui.add(egui::DragValue::new(&mut self.guided.nm_ge_post[i]).range(0.0..=1e7).speed(10.0));
                        ui.end_row();
                    }
                });

                let res = compute_gastric_emptying(self.guided.nm_ge_ant, self.guided.nm_ge_post)?;
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{}: 1 h {:.1}%  ·  2 h {:.1}%  ·  4 h {:.1}%",
                        l("Retention", "Retención"),
                        res.ret_1h_pct,
                        res.ret_2h_pct,
                        res.ret_4h_pct,
                    ))
                    .strong(),
                );
                ui.label(
                    egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en })
                        .color(flag_color(ui, res.flag)),
                );
                Some(if es { res.interpretation_es } else { res.interpretation_en })
            }
            NucMedStudy::HidaGbef => {
                egui::Grid::new("guided_nm_hida_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    ui.label(l("Gallbladder pre-CCK counts:", "Vesícula pre-CCK (cuentas):"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_hida_gb_pre).range(0.0..=1e7).speed(10.0));
                    ui.end_row();
                    ui.label(l("Background pre-CCK:", "Fondo pre-CCK:"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_hida_bg_pre).range(0.0..=1e7).speed(5.0));
                    ui.end_row();
                    ui.label(l("Gallbladder post-CCK counts:", "Vesícula post-CCK (cuentas):"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_hida_gb_post).range(0.0..=1e7).speed(10.0));
                    ui.end_row();
                    ui.label(l("Background post-CCK:", "Fondo post-CCK:"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_hida_bg_post).range(0.0..=1e7).speed(5.0));
                    ui.end_row();
                });

                let res = compute_hida_gbef(
                    self.guided.nm_hida_gb_pre,
                    self.guided.nm_hida_bg_pre,
                    self.guided.nm_hida_gb_post,
                    self.guided.nm_hida_bg_post,
                )?;
                ui.add_space(6.0);
                ui.label(egui::RichText::new(format!("GBEF: {:.1}%", res.gbef_pct)).strong());
                ui.label(
                    egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en })
                        .color(flag_color(ui, res.flag)),
                );
                Some(if es { res.interpretation_es } else { res.interpretation_en })
            }
            NucMedStudy::DmsaThyroid => {
                egui::Grid::new("guided_nm_dt_grid").num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
                    ui.strong("DMSA");
                    ui.strong(l("Anterior", "Anterior"));
                    ui.strong(l("Posterior", "Posterior"));
                    ui.end_row();

                    ui.label(l("Left kidney", "Riñón izquierdo"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_dmsa_l_ant).range(0.0..=1e7).speed(10.0));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_dmsa_l_post).range(0.0..=1e7).speed(10.0));
                    ui.end_row();

                    ui.label(l("Right kidney", "Riñón derecho"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_dmsa_r_ant).range(0.0..=1e7).speed(10.0));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_dmsa_r_post).range(0.0..=1e7).speed(10.0));
                    ui.end_row();
                });
                ui.add_space(6.0);
                egui::Grid::new("guided_nm_raiu_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    ui.label(l("Neck counts:", "Cuentas cuello:"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_raiu_neck).range(0.0..=1e7).speed(10.0));
                    ui.end_row();
                    ui.label(l("Thigh background:", "Fondo muslo:"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_raiu_thigh).range(0.0..=1e7).speed(5.0));
                    ui.end_row();
                    ui.label(l("Dose standard counts:", "Cuentas estándar de dosis:"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_raiu_std).range(0.0..=1e7).speed(10.0));
                    ui.end_row();
                    ui.label(l("Room background:", "Fondo ambiental:"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_raiu_bg).range(0.0..=1e7).speed(5.0));
                    ui.end_row();
                });

                let res = compute_dmsa_and_thyroid(
                    [self.guided.nm_dmsa_l_ant, self.guided.nm_dmsa_l_post],
                    [self.guided.nm_dmsa_r_ant, self.guided.nm_dmsa_r_post],
                    [
                        self.guided.nm_raiu_neck,
                        self.guided.nm_raiu_thigh,
                        self.guided.nm_raiu_std,
                        self.guided.nm_raiu_bg,
                    ],
                )?;
                ui.add_space(6.0);
                let raiu_txt = res.raiu_pct.map(|r| format!("{r:.1}%")).unwrap_or_else(|| "—".into());
                ui.label(
                    egui::RichText::new(format!(
                        "DMSA L {:.1}% / R {:.1}%  ·  RAIU: {}",
                        res.dmsa_left_pct, res.dmsa_right_pct, raiu_txt,
                    ))
                    .strong(),
                );
                ui.label(
                    egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en })
                        .color(flag_color(ui, res.flag)),
                );
                Some(if es { res.interpretation_es } else { res.interpretation_en })
            }
            NucMedStudy::ParathyroidMibi => {
                egui::Grid::new("guided_nm_para_grid").num_columns(3).spacing([10.0, 4.0]).show(ui, |ui| {
                    ui.label("");
                    ui.strong(l("Early (15 min)", "Precoz (15 min)"));
                    ui.strong(l("Delayed (2 h)", "Tardía (2 h)"));
                    ui.end_row();
                    let labels = [
                        l("Lesion counts:", "Cuentas lesión:"),
                        l("Thyroid counts:", "Cuentas tiroides:"),
                        l("Background counts:", "Cuentas fondo:"),
                    ];
                    for (i, lbl) in labels.iter().enumerate() {
                        ui.label(*lbl);
                        ui.add(egui::DragValue::new(&mut self.guided.nm_para_early[i]).range(0.0..=1e7).speed(10.0));
                        ui.add(egui::DragValue::new(&mut self.guided.nm_para_delayed[i]).range(0.0..=1e7).speed(10.0));
                        ui.end_row();
                    }
                    ui.label(l("Delay interval (h):", "Intervalo tardío (h):"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_para_delay_h).range(0.25..=6.0).speed(0.1).fixed_decimals(2));
                    ui.label("");
                    ui.end_row();
                });
                let res = compute_parathyroid_mibi(
                    self.guided.nm_para_early,
                    self.guided.nm_para_delayed,
                    self.guided.nm_para_delay_h,
                )?;
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!(
                        "L/T {:.2} -> {:.2}  ·  RI: {:+.1}%  ·  WO Lesion {:.1}% / Thyroid {:.1}%",
                        res.early_lt_ratio,
                        res.delayed_lt_ratio,
                        res.retention_index_pct,
                        res.lesion_washout_pct,
                        res.thyroid_washout_pct,
                    ))
                    .strong(),
                );
                ui.label(
                    egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en })
                        .color(flag_color(ui, res.flag)),
                );
                Some(if es { res.interpretation_es } else { res.interpretation_en })
            }
            NucMedStudy::SalivaryGland => {
                egui::Grid::new("guided_nm_sal_grid").num_columns(3).spacing([10.0, 4.0]).show(ui, |ui| {
                    ui.label("");
                    ui.strong(l("Pre-stimulus", "Pre-estímulo"));
                    ui.strong(l("Post-stimulus", "Post-estímulo"));
                    ui.end_row();
                    ui.label(l("Left Parotid:", "Parótida izquierda:"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_sal_parotid_l[0]).range(0.0..=1e7).speed(10.0));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_sal_parotid_l[1]).range(0.0..=1e7).speed(10.0));
                    ui.end_row();
                    ui.label(l("Right Parotid:", "Parótida derecha:"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_sal_parotid_r[0]).range(0.0..=1e7).speed(10.0));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_sal_parotid_r[1]).range(0.0..=1e7).speed(10.0));
                    ui.end_row();
                    ui.label(l("Left Submandibular:", "Submandibular izquierda:"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_sal_submand_l[0]).range(0.0..=1e7).speed(10.0));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_sal_submand_l[1]).range(0.0..=1e7).speed(10.0));
                    ui.end_row();
                    ui.label(l("Right Submandibular:", "Submandibular derecha:"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_sal_submand_r[0]).range(0.0..=1e7).speed(10.0));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_sal_submand_r[1]).range(0.0..=1e7).speed(10.0));
                    ui.end_row();
                    ui.label(l("Background counts:", "Cuentas fondo:"));
                    ui.add(egui::DragValue::new(&mut self.guided.nm_sal_bg).range(0.0..=1e7).speed(5.0));
                    ui.label("");
                    ui.end_row();
                });
                let res = compute_salivary_scintigraphy(
                    self.guided.nm_sal_parotid_l,
                    self.guided.nm_sal_parotid_r,
                    self.guided.nm_sal_submand_l,
                    self.guided.nm_sal_submand_r,
                    self.guided.nm_sal_bg,
                )?;
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!(
                        "Parotid EF L {:.1}% / R {:.1}% (L {:.0}%)  ·  Submandibular EF L {:.1}% / R {:.1}% (L {:.0}%)",
                        res.parotid_l_ef_pct,
                        res.parotid_r_ef_pct,
                        res.parotid_l_share_pct,
                        res.submand_l_ef_pct,
                        res.submand_r_ef_pct,
                        res.submand_l_share_pct,
                    ))
                    .strong(),
                );
                ui.label(
                    egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en })
                        .color(flag_color(ui, res.flag)),
                );
                Some(if es { res.interpretation_es } else { res.interpretation_en })
            }
        }
    }

    fn draw_guided_mr_quant(
        &mut self,
        ui: &mut egui::Ui,
        es: bool,
        run_mr_perf_map: &mut bool,
    ) -> Option<String> {
        ui.heading(l("MR Diffusion, DTI & Perfusion", "Difusión, DTI y perfusión RM"));
        ui.label(
            egui::RichText::new("Le Bihan 1988 (IVIM); Basser & Pierpaoli 1996 (DTI); Law 2008 / DEFUSE 3 (DSC)")
                .small()
                .color(theme::dim_text(ui)),
        );
        ui.add_space(4.0);
        if ui
            .button(l(
                "Compute Pixel-Wise rCBV Map (Active Dynamic MR)",
                "Calcular mapa rCBV píxel a píxel (RM dinámica activa)",
            ))
            .clicked()
        {
            *run_mr_perf_map = true;
        }
        if let Some(ref st) = self.guided.mr_perf_status {
            ui.label(egui::RichText::new(st).small().color(theme::dim_text(ui)));
        }
        if let Some(ref tex) = self.guided.mr_perf_tex {
            ui.image((tex.id(), egui::vec2(145.0, 145.0)));
        }
        ui.add_space(4.0);

        ui.horizontal_wrapped(|ui| {
            for mode in MrQuantMode::ALL {
                ui.selectable_value(&mut self.guided.mrq_mode, mode, mode.label(es));
            }
        });
        ui.separator();

        match self.guided.mrq_mode {
            MrQuantMode::DwiIvim => {
                ui.horizontal(|ui| {
                    ui.strong(l("Multi-b DWI signal decay", "Caída de señal DWI multi-b"));
                    if ui.small_button(l("Add b-value", "Añadir valor b")).clicked() && self.guided.mrq_dwi.len() < 10 {
                        let next_b = self.guided.mrq_dwi.last().map(|s| s.b_value + 200.0).unwrap_or(0.0);
                        let next_s = self.guided.mrq_dwi.last().map(|s| (s.signal * 0.8).max(1.0)).unwrap_or(500.0);
                        self.guided.mrq_dwi.push(DwiSample { b_value: next_b, signal: next_s });
                    }
                });
                let mut remove_idx: Option<usize> = None;
                egui::Grid::new("guided_mrq_dwi_grid").num_columns(3).spacing([10.0, 4.0]).show(ui, |ui| {
                    ui.label("b (s/mm²)");
                    ui.label(l("Signal", "Señal"));
                    ui.label("");
                    ui.end_row();
                    let can_del = self.guided.mrq_dwi.len() > 2;
                    for (i, pt) in self.guided.mrq_dwi.iter_mut().enumerate() {
                        ui.add(egui::DragValue::new(&mut pt.b_value).range(0.0..=5000.0).speed(10.0).fixed_decimals(0));
                        ui.add(egui::DragValue::new(&mut pt.signal).range(0.1..=1e6).speed(5.0).fixed_decimals(1));
                        if can_del && i > 0 && ui.small_button("✕").clicked() {
                            remove_idx = Some(i);
                        } else {
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
                if let Some(i) = remove_idx {
                    self.guided.mrq_dwi.remove(i);
                }
                let res = compute_dwi_ivim(&self.guided.mrq_dwi)?;
                ui.add_space(6.0);
                let ivim_line = match (res.ivim_d_e3, res.ivim_f_pct) {
                    (Some(d), Some(f)) => format!("  ·  IVIM D: {d:.2}  ·  f: {f:.1}%"),
                    _ => String::new(),
                };
                ui.label(
                    egui::RichText::new(format!("ADC: {:.2} ×10⁻³ mm²/s{}", res.adc_e3, ivim_line)).strong(),
                );
                ui.label(
                    egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en })
                        .color(flag_color(ui, res.flag)),
                );
                Some(if es { res.interpretation_es } else { res.interpretation_en })
            }
            MrQuantMode::DtiTensor => {
                egui::Grid::new("guided_mrq_dti_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    ui.label("λ₁ (×10⁻³ mm²/s):");
                    ui.add(egui::DragValue::new(&mut self.guided.mrq_l1).range(0.01..=5.0).speed(0.02).fixed_decimals(2));
                    ui.end_row();
                    ui.label("λ₂ (×10⁻³ mm²/s):");
                    ui.add(egui::DragValue::new(&mut self.guided.mrq_l2).range(0.01..=5.0).speed(0.02).fixed_decimals(2));
                    ui.end_row();
                    ui.label("λ₃ (×10⁻³ mm²/s):");
                    ui.add(egui::DragValue::new(&mut self.guided.mrq_l3).range(0.01..=5.0).speed(0.02).fixed_decimals(2));
                    ui.end_row();
                });
                let res = compute_dti_metrics(self.guided.mrq_l1, self.guided.mrq_l2, self.guided.mrq_l3)?;
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!(
                        "FA: {:.2}  ·  MD: {:.2}  ·  AD: {:.2}  ·  RD: {:.2} (×10⁻³ mm²/s)",
                        res.fa, res.md_e3, res.ad_e3, res.rd_e3,
                    ))
                    .strong(),
                );
                ui.label(
                    egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en })
                        .color(flag_color(ui, res.flag)),
                );
                Some(if es { res.interpretation_es } else { res.interpretation_en })
            }
            MrQuantMode::DscPerfusion => {
                egui::Grid::new("guided_mrq_dsc_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    ui.label(l("Lesion CBV:", "CBV lesión:"));
                    ui.add(egui::DragValue::new(&mut self.guided.mrq_lesion_cbv).range(0.0..=50.0).speed(0.1).fixed_decimals(2));
                    ui.end_row();
                    ui.label(l("Reference WM CBV:", "CBV sustancia blanca ref.:"));
                    ui.add(egui::DragValue::new(&mut self.guided.mrq_ref_cbv).range(0.05..=50.0).speed(0.1).fixed_decimals(2));
                    ui.end_row();
                    ui.label(l("Lesion CBF:", "CBF lesión:"));
                    ui.add(egui::DragValue::new(&mut self.guided.mrq_lesion_cbf).range(0.0..=500.0).speed(1.0).fixed_decimals(1));
                    ui.end_row();
                    ui.label(l("Reference WM CBF:", "CBF sustancia blanca ref.:"));
                    ui.add(egui::DragValue::new(&mut self.guided.mrq_ref_cbf).range(0.1..=500.0).speed(1.0).fixed_decimals(1));
                    ui.end_row();
                    ui.label("MTT (s):");
                    ui.add(egui::DragValue::new(&mut self.guided.mrq_mtt_s).range(0.0..=30.0).speed(0.1).fixed_decimals(1));
                    ui.end_row();
                    ui.label("Tmax (s):");
                    ui.add(egui::DragValue::new(&mut self.guided.mrq_tmax_s).range(0.0..=30.0).speed(0.1).fixed_decimals(1));
                    ui.end_row();
                });
                let res = compute_dsc_perfusion(
                    self.guided.mrq_lesion_cbv,
                    self.guided.mrq_ref_cbv,
                    self.guided.mrq_lesion_cbf,
                    self.guided.mrq_ref_cbf,
                    self.guided.mrq_mtt_s,
                    self.guided.mrq_tmax_s,
                )?;
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!(
                        "rCBV: {:.2}  ·  rCBF: {:.2}  ·  MTT: {:.1} s  ·  Tmax: {:.1} s",
                        res.rcbv, res.rcbf, self.guided.mrq_mtt_s, self.guided.mrq_tmax_s,
                    ))
                    .strong(),
                );
                ui.label(
                    egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en })
                        .color(flag_color(ui, res.flag)),
                );
                Some(if es { res.interpretation_es } else { res.interpretation_en })
            }
            MrQuantMode::ExtendedTofts => {
                egui::Grid::new("guided_mrq_tofts_hdr").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                    ui.label(l("Bolus arrival (min):", "Llegada del bolo (min):"));
                    ui.add(egui::DragValue::new(&mut self.guided.mrq_tofts_t0).range(0.0..=5.0).speed(0.02).fixed_decimals(2));
                    ui.end_row();
                    ui.label(l("Hematocrit:", "Hematocrito:"));
                    ui.add(egui::DragValue::new(&mut self.guided.mrq_tofts_hct).range(0.15..=0.70).speed(0.01).fixed_decimals(2));
                    ui.end_row();
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.strong(l(
                        "Tissue Gd concentration curve (Parker AIF)",
                        "Curva de concentración Gd tisular (AIF Parker)",
                    ));
                    if ui.small_button(l("Add timepoint", "Añadir punto")).clicked()
                        && self.guided.mrq_tofts.len() < 16
                    {
                        let next_t = self.guided.mrq_tofts.last().map(|s| s.time_min + 0.5).unwrap_or(0.0);
                        let next_c = self.guided.mrq_tofts.last().map(|s| (s.conc_mm * 0.9).max(0.0)).unwrap_or(0.2);
                        self.guided.mrq_tofts.push(ToftsSample { time_min: next_t, conc_mm: next_c });
                    }
                });
                let mut remove_idx: Option<usize> = None;
                egui::Grid::new("guided_mrq_tofts_grid").num_columns(3).spacing([10.0, 4.0]).show(ui, |ui| {
                    ui.label("t (min)");
                    ui.label("Ct (mM)");
                    ui.label("");
                    ui.end_row();
                    let can_del = self.guided.mrq_tofts.len() > 4;
                    for (i, pt) in self.guided.mrq_tofts.iter_mut().enumerate() {
                        ui.add(egui::DragValue::new(&mut pt.time_min).range(0.0..=30.0).speed(0.05).fixed_decimals(2));
                        ui.add(egui::DragValue::new(&mut pt.conc_mm).range(0.0..=20.0).speed(0.02).fixed_decimals(3));
                        if can_del && i > 0 && ui.small_button("✕").clicked() {
                            remove_idx = Some(i);
                        } else {
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
                if let Some(i) = remove_idx {
                    self.guided.mrq_tofts.remove(i);
                }
                let res = compute_extended_tofts(
                    &self.guided.mrq_tofts,
                    self.guided.mrq_tofts_t0,
                    self.guided.mrq_tofts_hct,
                )?;
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!(
                        "Ktrans: {:.3} min⁻¹  ·  ve: {:.2}  ·  vp: {:.3}  ·  kep: {:.2} min⁻¹  ·  R²: {:.3}",
                        res.ktrans, res.ve, res.vp, res.kep, res.r_squared,
                    ))
                    .strong(),
                );
                ui.label(
                    egui::RichText::new(if es { &res.interpretation_es } else { &res.interpretation_en })
                        .color(flag_color(ui, res.flag)),
                );
                Some(if es { res.interpretation_es } else { res.interpretation_en })
            }
        }
    }

    fn extract_l3_from_active_viewport(&mut self) {
        let Some(frame) = self.viewport_frame(self.active_viewport) else {
            self.message = Some(l("Open an axial CT slice first.", "Abra primero un corte axial de TC.").into());
            return;
        };
        let Some((row_mm, col_mm)) = frame.spacing else {
            self.message = Some(l("This image has no calibrated pixel spacing (mm).", "Esta imagen no tiene espaciado de píxel calibrado (mm).").into());
            return;
        };
        let Pixels::Gray(ref vals) = frame.pixels else {
            self.message = Some(l("L3 CT analysis requires a grayscale HU image.", "El análisis L3 en TC requiere una imagen en escala de grises (UH).").into());
            return;
        };
        if let Some((sma, smd, vat, sat)) = estimate_l3_areas_from_hu_slice(
            vals,
            frame.width as usize,
            frame.height as usize,
            row_mm,
            col_mm,
        ) {
            self.guided.l3_sma = (sma * 10.0).round() / 10.0;
            self.guided.l3_smd = (smd * 10.0).round() / 10.0;
            self.guided.l3_vat = (vat * 10.0).round() / 10.0;
            self.guided.l3_sat = (sat * 10.0).round() / 10.0;
            self.message = Some(l("Estimated L3 tissue areas from the active CT slice.", "Áreas tisulares L3 estimadas desde el corte TC activo.").into());
        }
    }

    fn run_emphysema_on_active_volume(&mut self) {
        let Some(key) = self.viewports.get(self.active_viewport).and_then(|v| v.selected) else {
            self.guided.emphysema_status = Some(l("Open a 3D chest CT series first.", "Abra primero una serie de TC de tórax 3D.").into());
            return;
        };
        let Some(vol) = self.volumes.get(&key) else {
            self.guided.emphysema_status = Some(l("3D volume is not loaded yet — switch to MPR or wait for volume build.", "El volumen 3D aún no está cargado; abra MPR o espere a que se construya.").into());
            return;
        };
        let lobe_info = self
            .anatomy_overlay
            .as_ref()
            .filter(|ov| ov.series_key == key && ov.labels.len() == vol.voxels.len())
            .map(|ov| {
                let names: Vec<(u16, String)> = ov.structures.iter().map(|s| (s.id, s.name.clone())).collect();
                (ov.labels.as_slice(), names)
            });
        let lobe_ref = lobe_info.as_ref().map(|(l, n)| (*l, n.as_slice()));
        match compute_emphysema_from_volume(vol, lobe_ref) {
            Some(res) => {
                self.guided.emphysema_status = Some(if res.used_anatomy_lobes {
                    l("Computed using loaded anatomy lobe mask.", "Calculado con la máscara anatómica de lóbulos cargada.").into()
                } else {
                    l("Computed using automatic HU lung zones (run TotalSegmentator or load DICOM SEG for exact lobes).", "Calculado con zonas pulmonares automáticas por UH (ejecute TotalSegmentator o cargue DICOM SEG para lóbulos exactos).").into()
                });
                self.guided.emphysema_result = Some(res);
            }
            None => {
                self.guided.emphysema_status = Some(l("No aerated lung parenchyma (−1024 to −250 HU) detected in this volume.", "No se detectó parénquima pulmonar aireado (−1024 a −250 UH) en este volumen.").into());
            }
        }
    }

    fn run_pet_burden_on_active_volume(&mut self) {
        let Some(key) = self.viewports.get(self.active_viewport).and_then(|v| v.selected) else {
            self.guided.pet_status = Some(l("Open a 3D PET series first.", "Abra primero una serie PET 3D.").into());
            return;
        };
        let Some(vol) = self.volumes.get(&key) else {
            self.guided.pet_status = Some(
                l(
                    "3D volume is not loaded yet — switch to MPR or wait for volume build.",
                    "El volumen 3D aún no está cargado; abra MPR o espere a que se construya.",
                )
                .into(),
            );
            return;
        };
        match compute_pet_burden_from_volume(vol, &self.guided.pet_cfg) {
            Some(res) => {
                self.guided.pet_status = Some(if res.suv_calibrated {
                    l(
                        "PET burden computed using calibrated DICOM SUVbw.",
                        "Carga PET calculada con SUVbw DICOM calibrado.",
                    )
                    .into()
                } else {
                    l(
                        "PET burden computed on raw pixel activity (DICOM SUV tags missing).",
                        "Carga PET calculada sobre actividad sin calibrar (faltan etiquetas DICOM de SUV).",
                    )
                    .into()
                });
                self.guided.pet_result = Some(res);
            }
            None => {
                self.guided.pet_result = None;
                self.guided.pet_status = Some(
                    l(
                        "No lesions above threshold and minimum volume were found in this volume.",
                        "No se encontraron lesiones por encima del umbral y volumen mínimo en este volumen.",
                    )
                    .into(),
                );
            }
        }
    }

    fn pull_aortic_diameter_from_cpr(&mut self) {
        if let Some(cpr) = self.cpr.as_ref()
            && let Some((_, Some(ref prof))) = cpr.stenosis_cache
            && let Some(sec) = prof.sections.iter().min_by_key(|s| s.col.abs_diff(cpr.cross_col))
            && sec.area_mm2 > 0.0
            && sec.min_diameter_mm > 0.0
        {
            let max_d = (4.0 * sec.area_mm2 / (std::f64::consts::PI * sec.min_diameter_mm))
                .max(sec.min_diameter_mm);
            self.guided.aortic_max_mm = (max_d * 10.0).round() / 10.0;
            self.guided.aortic_min_mm = (sec.min_diameter_mm * 10.0).round() / 10.0;
            self.message = Some(l("Imported perpendicular vessel diameters from active Curved MPR.", "Diámetros perpendiculares importados desde el MPR curvo activo.").into());
            return;
        }
        self.message = Some(l("Open Curved MPR and run Vessel Stenosis to import live perpendicular diameters.", "Abra MPR curvo y ejecute Estenosis vascular para importar diámetros perpendiculares en vivo.").into());
    }

    /// Collects calibrated mm lengths of `Measure::Length` ROIs on the active viewport's current slice.
    fn active_slice_length_mms(&self) -> Vec<f64> {
        let vp_idx = self.active_viewport;
        let Some(key) = self.viewport_measure_key(vp_idx) else {
            return Vec::new();
        };
        let Some(frame) = self.viewport_frame(vp_idx) else {
            return Vec::new();
        };
        let Some((sp_r, sp_c)) = self.effective_spacing_for_viewport(vp_idx, frame) else {
            return Vec::new();
        };
        let Some(list) = self.measures.get(&key) else {
            return Vec::new();
        };
        list.iter()
            .filter_map(|m| match m {
                super::Measure::Length(a, b) => {
                    let dx = (b.x - a.x) as f64 * sp_c;
                    let dy = (b.y - a.y) as f64 * sp_r;
                    let mm = (dx * dx + dy * dy).sqrt();
                    (mm > 0.0).then_some(mm)
                }
                _ => None,
            })
            .collect()
    }

    /// Computes total Agatston score (`≥ 130 HU`) across closed ROIs on the active slice.
    fn active_slice_agatston_score(&self) -> Option<f64> {
        let vp_idx = self.active_viewport;
        let key = self.viewport_measure_key(vp_idx)?;
        let frame = self.viewport_frame(vp_idx)?;
        let (sp_r, sp_c) = self.effective_spacing_for_viewport(vp_idx, frame)?;
        let list = self.measures.get(&key)?;
        let px_area = (sp_r * sp_c) as f32;
        let thickness = frame.slice_thickness.unwrap_or(3.0).max(0.1) as f32;
        let mut total = crate::roi::statistics::CalciumScoreSums::ZERO;
        let mut any = false;
        for m in list {
            let outline: Vec<crate::roi::RoiPoint> = match m {
                super::Measure::Oval(a, b) => {
                    let cx = (a.x + b.x) * 0.5;
                    let cy = (a.y + b.y) * 0.5;
                    let rx = (b.x - a.x).abs() * 0.5;
                    let ry = (b.y - a.y).abs() * 0.5;
                    (0..48)
                        .map(|k| {
                            let t = (k as f32 / 48.0) * std::f32::consts::TAU;
                            crate::roi::RoiPoint::new(
                                (cx + rx * t.cos()) as f64,
                                (cy + ry * t.sin()) as f64,
                            )
                        })
                        .collect()
                }
                super::Measure::Rect(a, b) => vec![
                    crate::roi::RoiPoint::new(a.x as f64, a.y as f64),
                    crate::roi::RoiPoint::new(b.x as f64, a.y as f64),
                    crate::roi::RoiPoint::new(b.x as f64, b.y as f64),
                    crate::roi::RoiPoint::new(a.x as f64, b.y as f64),
                ],
                super::Measure::Polygon(pts) | super::Measure::Pencil(pts) if pts.len() >= 3 => {
                    pts.iter()
                        .map(|p| crate::roi::RoiPoint::new(p.x as f64, p.y as f64))
                        .collect()
                }
                _ => continue,
            };
            let samples = crate::roi::sample_region_values(frame, &outline);
            let cs = crate::roi::statistics::CalciumScoreSums::from_hu_samples(
                &samples, px_area, thickness, 130.0,
            );
            if cs.score > 0.0 {
                total.add(cs);
                any = true;
            }
        }
        any.then_some(total.score as f64)
    }

    fn draw_guided_ellipsoid_ctr(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l("3-Axis Ellipsoid Volume & Cardiothoracic Ratio (CTR)", "Volumen elipsoide (3 ejes) e índice cardiotorácico (ICT)"));
        ui.add_space(4.0);

        let mut parts = Vec::new();

        // --- 3-Axis Ellipsoid Volume ---
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(l("3-Axis Ellipsoid Volume (V = π/6 · d1 · d2 · d3)", "Volumen elipsoide (V = π/6 · d1 · d2 · d3)")).strong());
                if ui
                    .small_button(l("Fill from last 3 Length ROIs", "Tomar de últimas 3 longitudes"))
                    .clicked()
                {
                    let lens = self.active_slice_length_mms();
                    if lens.len() >= 3 {
                        let n = lens.len();
                        self.guided.ell_d1 = (lens[n - 3] * 10.0).round() / 10.0;
                        self.guided.ell_d2 = (lens[n - 2] * 10.0).round() / 10.0;
                        self.guided.ell_d3 = (lens[n - 1] * 10.0).round() / 10.0;
                    }
                }
            });
            egui::Grid::new("guided_ell_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                ui.label(if es { "Estructura:" } else { "Structure:" });
                ui.add(egui::TextEdit::singleline(&mut self.guided.ell_label).desired_width(180.0));
                ui.end_row();
                ui.label(if es { "Diámetro 1 (AP / L, mm):" } else { "Diameter 1 (AP / L, mm):" });
                ui.add(egui::DragValue::new(&mut self.guided.ell_d1).range(0.1..=500.0).speed(0.5).suffix(" mm"));
                ui.end_row();
                ui.label(if es { "Diámetro 2 (Transv., mm):" } else { "Diameter 2 (Transv., mm):" });
                ui.add(egui::DragValue::new(&mut self.guided.ell_d2).range(0.1..=500.0).speed(0.5).suffix(" mm"));
                ui.end_row();
                ui.label(if es { "Diámetro 3 (CC / H, mm):" } else { "Diameter 3 (CC / H, mm):" });
                ui.add(egui::DragValue::new(&mut self.guided.ell_d3).range(0.1..=500.0).speed(0.5).suffix(" mm"));
                ui.end_row();
                ui.checkbox(&mut self.guided.ell_use_psa, if es { "Calcular densidad de PSA:" } else { "Compute Prostate PSA Density:" });
                ui.add_enabled(
                    self.guided.ell_use_psa,
                    egui::DragValue::new(&mut self.guided.ell_psa).range(0.01..=500.0).speed(0.1).suffix(" ng/mL"),
                );
                ui.end_row();
            });
            if let Some(res) = compute_ellipsoid_volume(
                &self.guided.ell_label,
                self.guided.ell_d1,
                self.guided.ell_d2,
                self.guided.ell_d3,
                self.guided.ell_use_psa.then_some(self.guided.ell_psa),
            ) {
                ui.colored_label(flag_color(ui, res.flag), &res.summary);
                parts.push(res.summary);
            }
        });

        ui.add_space(6.0);

        // --- Cardiothoracic Ratio (CTR) ---
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(l("Cardiothoracic Ratio (CTR)", "Índice cardiotorácico (ICT)")).strong());
                if ui
                    .small_button(l("Fill from last 2 Length ROIs", "Tomar de últimas 2 longitudes"))
                    .clicked()
                {
                    let lens = self.active_slice_length_mms();
                    if lens.len() >= 2 {
                        let n = lens.len();
                        let a = lens[n - 2];
                        let b = lens[n - 1];
                        self.guided.ctr_cardiac = (a.min(b) * 10.0).round() / 10.0;
                        self.guided.ctr_thoracic = (a.max(b) * 10.0).round() / 10.0;
                    }
                }
            });
            egui::Grid::new("guided_ctr_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                ui.label(if es { "Diámetro cardíaco transverso (mm):" } else { "Cardiac transverse diameter (mm):" });
                ui.add(egui::DragValue::new(&mut self.guided.ctr_cardiac).range(1.0..=400.0).speed(0.5).suffix(" mm"));
                ui.end_row();
                ui.label(if es { "Diámetro torácico interno (mm):" } else { "Internal thoracic diameter (mm):" });
                ui.add(egui::DragValue::new(&mut self.guided.ctr_thoracic).range(1.0..=600.0).speed(0.5).suffix(" mm"));
                ui.end_row();
            });
            if let Some(res) = compute_ctr(self.guided.ctr_cardiac, self.guided.ctr_thoracic) {
                ui.colored_label(flag_color(ui, res.flag), &res.summary);
                parts.push(res.summary);
            }
        });

        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    fn draw_guided_ortho(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l("Orthopaedics: LLD, HKA Mechanical Axis & Böhler's Angle", "Ortopedia: Dismetría (LLD), eje mecánico HKA y ángulo de Böhler"));
        ui.add_space(4.0);
        let mut parts = Vec::new();

        // 1. Leg-Length Discrepancy
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(egui::RichText::new(l("Leg-Length Discrepancy (LLD)", "Dismetría de miembros inferiores (LLD)")).strong());
            egui::Grid::new("guided_lld_grid").num_columns(4).spacing([10.0, 4.0]).show(ui, |ui| {
                ui.label(if es { "Fémur D:" } else { "Right Femur:" });
                ui.add(egui::DragValue::new(&mut self.guided.ortho_r_femur).range(50.0..=700.0).speed(0.5).suffix(" mm"));
                ui.label(if es { "Fémur I:" } else { "Left Femur:" });
                ui.add(egui::DragValue::new(&mut self.guided.ortho_l_femur).range(50.0..=700.0).speed(0.5).suffix(" mm"));
                ui.end_row();
                ui.label(if es { "Tibia D:" } else { "Right Tibia:" });
                ui.add(egui::DragValue::new(&mut self.guided.ortho_r_tibia).range(50.0..=700.0).speed(0.5).suffix(" mm"));
                ui.label(if es { "Tibia I:" } else { "Left Tibia:" });
                ui.add(egui::DragValue::new(&mut self.guided.ortho_l_tibia).range(50.0..=700.0).speed(0.5).suffix(" mm"));
                ui.end_row();
            });
            if let Some(res) = compute_lld(
                self.guided.ortho_r_femur,
                self.guided.ortho_r_tibia,
                self.guided.ortho_l_femur,
                self.guided.ortho_l_tibia,
            ) {
                ui.colored_label(flag_color(ui, res.flag), &res.summary);
                parts.push(res.summary);
            }
        });

        ui.add_space(6.0);

        // 2. HKA Mechanical Axis
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(egui::RichText::new(l("Hip-Knee-Ankle (HKA) Mechanical Axis", "Eje mecánico cadera-rodilla-tobillo (HKA)")).strong());
            ui.horizontal(|ui| {
                ui.label(if es { "Lado:" } else { "Side:" });
                ui.add(egui::TextEdit::singleline(&mut self.guided.ortho_hka_side).desired_width(70.0));
                ui.label(if es { "Ángulo HKA (180° = neutro):" } else { "HKA Angle (180° = neutral):" });
                ui.add(egui::DragValue::new(&mut self.guided.ortho_hka_deg).range(120.0..=240.0).speed(0.2).suffix("°"));
            });
            if let Some(res) = compute_hka(&self.guided.ortho_hka_side, self.guided.ortho_hka_deg) {
                ui.colored_label(flag_color(ui, res.flag), &res.summary);
                parts.push(res.summary);
            }
        });

        ui.add_space(6.0);

        // 3. Böhler's Calcaneal Angle
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(egui::RichText::new(l("Böhler's Calcaneal Angle (Normal 20°–40°)", "Ángulo calcáneo de Böhler (Normal 20°–40°)")).strong());
            ui.horizontal(|ui| {
                ui.label(if es { "Lado:" } else { "Side:" });
                ui.add(egui::TextEdit::singleline(&mut self.guided.ortho_bohler_side).desired_width(70.0));
                ui.label(if es { "Ángulo:" } else { "Angle:" });
                ui.add(egui::DragValue::new(&mut self.guided.ortho_bohler_deg).range(-30.0..=70.0).speed(0.2).suffix("°"));
            });
            if let Some(res) = compute_bohler(&self.guided.ortho_bohler_side, self.guided.ortho_bohler_deg) {
                ui.colored_label(flag_color(ui, res.flag), &res.summary);
                parts.push(res.summary);
            }
        });

        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    fn draw_guided_coronary_calcium(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l("Per-Vessel Coronary Artery Calcium (Agatston · CAC-DRS)", "Calcio coronario por vaso (Agatston · CAC-DRS)"));
        ui.label(
            egui::RichText::new(l(
                "Draw closed ROIs around calcified plaques (≥ 130 HU) on a non-contrast 3 mm cardiac CT and add each slice's Agatston score to LM, LAD, LCx, or RCA, or enter scores directly.",
                "Dibuje ROIs cerrados sobre placas calcificadas (≥ 130 HU) en TC cardíaco sin contraste de 3 mm y sume el Agatston a TCI, DA, CX o CD, o introdúzcalo manualmente.",
            ))
            .small()
            .color(theme::dim_text(ui)),
        );
        ui.add_space(6.0);

        let active_ca = self.active_slice_agatston_score();
        ui.horizontal_wrapped(|ui| {
            let cur_txt = match active_ca {
                Some(v) => format!("{} {:.1}", l("Active slice ROI Agatston:", "Agatston ROI corte activo:"), v),
                None => l("No calcified ROI (≥ 130 HU) on active slice.", "Sin ROI calcificado (≥ 130 HU) en el corte activo.").to_string(),
            };
            ui.label(egui::RichText::new(cur_txt).small().monospace());
            if let Some(v) = active_ca {
                if ui.small_button("+ LM").clicked() { self.guided.cac_lm += v; }
                if ui.small_button("+ LAD").clicked() { self.guided.cac_lad += v; }
                if ui.small_button("+ LCx").clicked() { self.guided.cac_lcx += v; }
                if ui.small_button("+ RCA").clicked() { self.guided.cac_rca += v; }
            }
            if ui.small_button(l("Reset All", "Reiniciar")).clicked() {
                self.guided.cac_lm = 0.0;
                self.guided.cac_lad = 0.0;
                self.guided.cac_lcx = 0.0;
                self.guided.cac_rca = 0.0;
            }
        });
        ui.add_space(6.0);

        egui::Grid::new("guided_cac_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            ui.label(if es { "Tronco coronario izquierdo (LM):" } else { "Left Main (LM):" });
            ui.add(egui::DragValue::new(&mut self.guided.cac_lm).range(0.0..=20000.0).speed(1.0).fixed_decimals(0));
            ui.end_row();
            ui.label(if es { "Descendente anterior (LAD):" } else { "Left Anterior Descending (LAD):" });
            ui.add(egui::DragValue::new(&mut self.guided.cac_lad).range(0.0..=20000.0).speed(1.0).fixed_decimals(0));
            ui.end_row();
            ui.label(if es { "Circunfleja (LCx):" } else { "Left Circumflex (LCx):" });
            ui.add(egui::DragValue::new(&mut self.guided.cac_lcx).range(0.0..=20000.0).speed(1.0).fixed_decimals(0));
            ui.end_row();
            ui.label(if es { "Coronaria derecha (RCA):" } else { "Right Coronary Artery (RCA):" });
            ui.add(egui::DragValue::new(&mut self.guided.cac_rca).range(0.0..=20000.0).speed(1.0).fixed_decimals(0));
            ui.end_row();
        });

        ui.add_space(8.0);
        let res = compute_coronary_calcium(
            self.guided.cac_lm,
            self.guided.cac_lad,
            self.guided.cac_lcx,
            self.guided.cac_rca,
        );
        ui.colored_label(
            flag_color(ui, res.flag),
            egui::RichText::new(format!(
                "{} {:.0}  ·  {}  ({} {})",
                l("Total Agatston:", "Agatston total:"),
                res.total_agatston,
                res.cac_drs,
                res.vessels_involved,
                l("vessel(s)", "vaso(s)")
            ))
            .strong()
            .size(14.0),
        );
        ui.label(res.risk_category);
        Some(res.summary)
    }

    fn draw_guided_qca(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l("Cath-Lab QCA (Quantitative Coronary Angiography)", "QCA Hemodinamia (Angiografía coronaria cuantitativa)"));
        ui.label(
            egui::RichText::new(l(
                "Tip: calibrate uncalibrated angiograms first via Right-click → Calibrate from last length (5F/6F/7F/8F catheter presets), then measure Prox RVD, Dist RVD, MLD, and lesion length.",
                "Consejo: calibre primero el angiograma con Clic derecho → Calibrar desde última longitud (preajustes de catéter 5F–8F) y mida RVD proximal/distal, MLD y longitud.",
            ))
            .small()
            .color(theme::dim_text(ui)),
        );
        ui.add_space(6.0);

        if ui
            .small_button(l("Fill RVD/MLD from last 3 Length ROIs", "Tomar RVD/MLD de últimas 3 longitudes"))
            .clicked()
        {
            let lens = self.active_slice_length_mms();
            if lens.len() >= 3 {
                let n = lens.len();
                self.guided.qca_prox_rvd = (lens[n - 3] * 100.0).round() / 100.0;
                self.guided.qca_mld = (lens[n - 2] * 100.0).round() / 100.0;
                self.guided.qca_dist_rvd = (lens[n - 1] * 100.0).round() / 100.0;
            }
        }
        ui.add_space(4.0);

        egui::Grid::new("guided_qca_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            ui.label(if es { "Vaso / Segmento:" } else { "Vessel / Segment:" });
            ui.add(egui::TextEdit::singleline(&mut self.guided.qca_vessel).desired_width(180.0));
            ui.end_row();
            ui.label(if es { "RVD proximal (mm):" } else { "Proximal RVD (mm):" });
            ui.add(egui::DragValue::new(&mut self.guided.qca_prox_rvd).range(0.5..=25.0).speed(0.05).fixed_decimals(2).suffix(" mm"));
            ui.end_row();
            ui.label(if es { "RVD distal (mm):" } else { "Distal RVD (mm):" });
            ui.add(egui::DragValue::new(&mut self.guided.qca_dist_rvd).range(0.5..=25.0).speed(0.05).fixed_decimals(2).suffix(" mm"));
            ui.end_row();
            ui.label(if es { "Diámetro luminal mínimo — MLD (mm):" } else { "Minimal Lumen Diameter — MLD (mm):" });
            ui.add(egui::DragValue::new(&mut self.guided.qca_mld).range(0.0..=25.0).speed(0.05).fixed_decimals(2).suffix(" mm"));
            ui.end_row();
            ui.label(if es { "Longitud de lesión (mm):" } else { "Lesion length (mm):" });
            ui.add(egui::DragValue::new(&mut self.guided.qca_len).range(0.5..=150.0).speed(0.2).fixed_decimals(1).suffix(" mm"));
            ui.end_row();
            ui.checkbox(&mut self.guided.qca_use_bif, if es { "Ángulo de bifurcación:" } else { "Bifurcation angle:" });
            ui.add_enabled(
                self.guided.qca_use_bif,
                egui::DragValue::new(&mut self.guided.qca_bif_deg).range(5.0..=175.0).speed(0.5).suffix("°"),
            );
            ui.end_row();
        });

        ui.add_space(8.0);
        let res = compute_qca(
            &self.guided.qca_vessel,
            self.guided.qca_prox_rvd,
            self.guided.qca_dist_rvd,
            self.guided.qca_mld,
            self.guided.qca_len,
            self.guided.qca_use_bif.then_some(self.guided.qca_bif_deg),
        )?;
        ui.colored_label(
            flag_color(ui, res.flag),
            egui::RichText::new(format!(
                "RVD: {:.2} mm  |  MLD: {:.2} mm  |  %DS: {:.1}%  |  %AS: {:.1}%",
                res.rvd_mm, res.mld_mm, res.pct_ds, res.pct_as
            ))
            .strong()
            .size(14.0),
        );
        ui.label(format!("{}: {}", l("ACC/AHA length class", "Clase longitud ACC/AHA"), res.acc_aha_length_class));
        if let Some(note) = res.bifurcation_note {
            ui.label(note);
        }
        Some(res.summary)
    }

    fn draw_guided_pirads(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l("Prostate MRI — PI-RADS v2.1", "RM de próstata — PI-RADS v2.1"));
        ui.label(
            egui::RichText::new("Turkbey et al., Eur Urol 2019; ACR PI-RADS v2.1 (PZ: DWI dominant + DCE upgrade; TZ: T2W dominant + DWI upgrade)")
                .small()
                .color(theme::dim_text(ui)),
        );
        ui.add_space(6.0);

        if ui
            .small_button(l(
                "Fill gland W/H/L from last 3 Length ROIs",
                "Tomar A/H/L prostáticos de últimas 3 longitudes",
            ))
            .clicked()
        {
            let lens = self.active_slice_length_mms();
            if lens.len() >= 3 {
                let n = lens.len();
                self.guided.pirads.gland_w_mm = (lens[n - 3] * 10.0).round() / 10.0;
                self.guided.pirads.gland_h_mm = (lens[n - 2] * 10.0).round() / 10.0;
                self.guided.pirads.gland_l_mm = (lens[n - 1] * 10.0).round() / 10.0;
            }
        }
        ui.add_space(4.0);

        egui::Grid::new("guided_pirads_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            ui.label(l("Zone:", "Zona:"));
            ui.horizontal(|ui| {
                for z in ProstateZone::ALL {
                    ui.selectable_value(&mut self.guided.pirads.zone, z, z.short_label(es));
                }
            });
            ui.end_row();

            ui.label(l("Side & Level:", "Lado y nivel:"));
            ui.horizontal(|ui| {
                for s in ProstateSide::ALL {
                    ui.selectable_value(&mut self.guided.pirads.side, s, s.label(es));
                }
                ui.separator();
                for lv in ProstateLevel::ALL {
                    ui.selectable_value(&mut self.guided.pirads.level, lv, lv.label(es));
                }
            });
            ui.end_row();

            ui.label(l("T2W score (1–5):", "Puntuación T2 (1–5):"));
            ui.horizontal(|ui| {
                for v in 1u8..=5 {
                    ui.selectable_value(&mut self.guided.pirads.t2w_score, v, v.to_string());
                }
            });
            ui.end_row();

            ui.label(l("DWI / ADC score (1–5):", "Puntuación DWI / ADC (1–5):"));
            ui.horizontal(|ui| {
                for v in 1u8..=5 {
                    ui.selectable_value(&mut self.guided.pirads.dwi_score, v, v.to_string());
                }
            });
            ui.end_row();

            ui.label(l("DCE (focal early enhancement):", "DCE (realce focal precoz):"));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.guided.pirads.dce_positive, false, l("Negative (-)", "Negativo (-)"));
                ui.selectable_value(&mut self.guided.pirads.dce_positive, true, l("Positive (+)", "Positivo (+)"));
            });
            ui.end_row();

            ui.label(l("Lesion max diameter (mm):", "Diámetro máx. lesión (mm):"));
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.guided.pirads.lesion_mm).range(1.0..=100.0).speed(0.5).suffix(" mm"));
                ui.checkbox(&mut self.guided.pirads.epe, l("Definite EPE / invasion", "EPE / invasión definida"));
            });
            ui.end_row();

            ui.label(l("Gland W × H × L (mm):", "Próstata A × H × L (mm):"));
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.guided.pirads.gland_w_mm).range(0.0..=150.0).speed(0.5).suffix(" mm"));
                ui.add(egui::DragValue::new(&mut self.guided.pirads.gland_h_mm).range(0.0..=150.0).speed(0.5).suffix(" mm"));
                ui.add(egui::DragValue::new(&mut self.guided.pirads.gland_l_mm).range(0.0..=150.0).speed(0.5).suffix(" mm"));
            });
            ui.end_row();

            ui.label(l("Serum PSA (ng/mL):", "PSA sérico (ng/mL):"));
            ui.add(egui::DragValue::new(&mut self.guided.pirads.psa_ng_ml).range(0.0..=500.0).speed(0.1).fixed_decimals(2).suffix(" ng/mL"));
            ui.end_row();
        });

        ui.add_space(8.0);
        let res = compute_pirads_v21(&self.guided.pirads);
        ui.colored_label(
            flag_color(ui, res.flag),
            egui::RichText::new(format!(
                "PI-RADS v2.1: {}{}",
                res.category,
                if res.upgraded_by_secondary {
                    l(" (upgraded by secondary sequence)", " (ascendido por secuencia secundaria)")
                } else {
                    ""
                }
            ))
            .strong()
            .size(16.0),
        );
        if let Some(v) = res.gland_volume_ml {
            let psad = res.psa_density.map(|d| format!("  |  PSAD: {d:.2} ng/mL/cm³")).unwrap_or_default();
            ui.label(format!("{}: {:.1} mL{}", l("Prostate volume", "Volumen prostático"), v, psad));
        }
        let text = if es { res.summary_es } else { res.summary_en };
        ui.label(&text);
        Some(text)
    }

    fn draw_guided_lung_nodule(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l(
            "Pulmonary Nodule Workup (Fleischner 2017 · ACR Lung-RADS v2022)",
            "Nódulo pulmonar (Fleischner 2017 · ACR Lung-RADS v2022)",
        ));
        ui.label(
            egui::RichText::new("MacMahon et al., Radiology 2017; Christensen et al., JACR 2024")
                .small()
                .color(theme::dim_text(ui)),
        );
        ui.add_space(6.0);

        if ui
            .small_button(l(
                "Fill Long × Short from last 2 Length ROIs",
                "Tomar Largo × Corto de últimas 2 longitudes",
            ))
            .clicked()
        {
            let lens = self.active_slice_length_mms();
            if lens.len() >= 2 {
                let n = lens.len();
                let a = (lens[n - 2] * 10.0).round() / 10.0;
                let b = (lens[n - 1] * 10.0).round() / 10.0;
                self.guided.lung_nodule.long_mm = a.max(b);
                self.guided.lung_nodule.short_mm = a.min(b);
            }
        }
        ui.add_space(4.0);

        egui::Grid::new("guided_lung_nodule_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            ui.label(l("Guideline:", "Guía clínica:"));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.guided.lung_nodule.guideline, NoduleGuideline::LungRads2022, "Lung-RADS v2022");
                ui.selectable_value(&mut self.guided.lung_nodule.guideline, NoduleGuideline::Fleischner2017, "Fleischner 2017");
            });
            ui.end_row();

            ui.label(l("Attenuation:", "Atenuación:"));
            ui.horizontal(|ui| {
                for a in NoduleAttenuation::ALL {
                    ui.selectable_value(&mut self.guided.lung_nodule.attenuation, a, a.label(es));
                }
            });
            ui.end_row();

            ui.label(l("Long × Short axis (mm):", "Eje largo × corto (mm):"));
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.guided.lung_nodule.long_mm).range(1.0..=120.0).speed(0.2).fixed_decimals(1).suffix(" mm"));
                ui.label("×");
                ui.add(egui::DragValue::new(&mut self.guided.lung_nodule.short_mm).range(1.0..=120.0).speed(0.2).fixed_decimals(1).suffix(" mm"));
            });
            ui.end_row();

            if self.guided.lung_nodule.attenuation == NoduleAttenuation::PartSolid {
                ui.label(l("Solid component (mm):", "Componente sólido (mm):"));
                ui.add(egui::DragValue::new(&mut self.guided.lung_nodule.solid_component_mm).range(0.0..=120.0).speed(0.2).fixed_decimals(1).suffix(" mm"));
                ui.end_row();
            }

            ui.label(l("Modifiers:", "Modificadores:"));
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.guided.lung_nodule.high_risk, l("High risk", "Alto riesgo"));
                ui.checkbox(&mut self.guided.lung_nodule.multiple_nodules, l("Multiple", "Múltiples"));
                ui.checkbox(&mut self.guided.lung_nodule.suspicious_features, l("Suspicious (4X)", "Sospechoso (4X)"));
            });
            ui.end_row();

            ui.label(l("Prior diameter / interval (VDT):", "Diámetro previo / intervalo (TDV):"));
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.guided.lung_nodule.prior_mean_mm).range(0.0..=120.0).speed(0.2).fixed_decimals(1).suffix(" mm"));
                ui.add(egui::DragValue::new(&mut self.guided.lung_nodule.interval_days).range(0.0..=3650.0).speed(5.0).fixed_decimals(0).suffix(" d"));
            });
            ui.end_row();
        });

        ui.add_space(8.0);
        let res = compute_lung_nodule_workup(&self.guided.lung_nodule)?;
        ui.colored_label(
            flag_color(ui, res.flag),
            egui::RichText::new(format!(
                "{}  |  Mean: {:.1} mm  |  Vol: {:.0} mm³{}",
                res.category_code,
                res.mean_diameter_mm,
                res.est_volume_mm3,
                res.vdt_days.map(|d| format!("  |  VDT: {d:.0} d")).unwrap_or_default()
            ))
            .strong()
            .size(15.0),
        );
        ui.label(if es { &res.recommendation_es } else { &res.recommendation_en });
        Some(if es { res.summary_es } else { res.summary_en })
    }

    fn compute_active_breast_dce_map(&mut self, ctx: &egui::Context) {
        let Some((si, ri)) = self.viewports[self.active_viewport].selected else {
            self.guided.breast_dce_status = Some(
                l("Open a dynamic Breast MRI study first.", "Abra primero un estudio dinámico de RM mamaria.").to_string(),
            );
            return;
        };
        let Some(study) = self.study_at(si).cloned() else {
            return;
        };
        let Some(cur_series) = study.series.get(ri) else {
            return;
        };
        let cur_slice = self.viewports[self.active_viewport].slice;
        let target_len = cur_series.slices.len();

        // Collect matching phase slices across sibling series of identical slice count,
        // or evenly spaced frames inside the active series if it holds a 4D single-series dynamic stack.
        let mut phase_frames: Vec<(f64, crate::frame::Frame)> = Vec::new();
        let matching_series: Vec<usize> = study
            .series
            .iter()
            .enumerate()
            .filter(|(_, s)| s.slices.len() == target_len && cur_slice < s.slices.len())
            .map(|(idx, _)| idx)
            .collect();

        if matching_series.len() >= 3 {
            for (k, &sidx) in matching_series.iter().take(6).enumerate() {
                let sl = &study.series[sidx].slices[cur_slice];
                if let Ok(fr) = crate::frame::load_frame(&sl.path, sl.frame) {
                    phase_frames.push((k as f64 * 1.5, fr));
                }
            }
        } else if target_len >= 3 {
            let idxs = [0usize, target_len / 3, (2 * target_len) / 3, target_len - 1];
            for (k, &idx) in idxs.iter().enumerate() {
                let sl = &cur_series.slices[idx];
                if let Ok(fr) = crate::frame::load_frame(&sl.path, sl.frame) {
                    phase_frames.push((k as f64 * 1.5, fr));
                }
            }
        }

        if phase_frames.len() < 3 {
            self.guided.breast_dce_status = Some(
                l(
                    "Need at least 3 dynamic phases with matching dimensions.",
                    "Se necesitan al menos 3 fases dinámicas con dimensiones coincidentes.",
                )
                .to_string(),
            );
            return;
        }
        let w = phase_frames[0].1.width as usize;
        let h = phase_frames[0].1.height as usize;
        let mut buffers: Vec<(f64, Vec<f32>)> = Vec::new();
        for (t, fr) in &phase_frames {
            if fr.width as usize != w || fr.height as usize != h {
                continue;
            }
            if let Pixels::Gray(vals) = &fr.pixels {
                buffers.push((*t, vals.clone()));
            }
        }
        let refs: Vec<(f64, &[f32])> = buffers.iter().map(|(t, v)| (*t, v.as_slice())).collect();
        let Some(maps) = compute_breast_dce_pixel_maps(w, h, &refs, self.guided.breast_enh_thresh_pct, 0.05) else {
            self.guided.breast_dce_status = Some(
                l("Could not compute kinetic map on active slice.", "No se pudo calcular el mapa cinético en el corte activo.").to_string(),
            );
            return;
        };

        // Composite 6-colour kinetic RGBA over baseline grayscale anatomy for immediate visual review.
        let base = &buffers[0].1;
        let max_v = base.iter().copied().fold(1.0f32, f32::max);
        let mut rgba = vec![0u8; w * h * 4];
        for i in 0..(w * h) {
            let g = ((base[i].max(0.0) / max_v).clamp(0.0, 1.0) * 255.0) as u8;
            let k = &maps.kinetic_rgba[i * 4..i * 4 + 4];
            let a = k[3] as f32 / 255.0;
            let r = (g as f32 * (1.0 - a) + k[0] as f32 * a).round() as u8;
            let gg = (g as f32 * (1.0 - a) + k[1] as f32 * a).round() as u8;
            let b = (g as f32 * (1.0 - a) + k[2] as f32 * a).round() as u8;
            rgba[i * 4..i * 4 + 4].copy_from_slice(&[r, gg, b, 255]);
        }
        let ci = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
        self.guided.breast_dce_tex = Some(ctx.load_texture(
            "guided_breast_dce_kinetic",
            ci,
            egui::TextureOptions::LINEAR,
        ));
        self.guided.breast_dce_status = Some(crate::i18n::lf(
            "Computed 6-colour kinetic map across {n} phases ({w}×{h}).",
            "Mapa cinético de 6 colores calculado en {n} fases ({w}×{h}).",
            &[("n", &refs.len()), ("w", &w), ("h", &h)],
        ));
        self.guided.breast_dce_map = Some(maps);
    }

    fn draw_guided_couinaud(&mut self, ui: &mut egui::Ui, es: bool) -> Option<String> {
        ui.heading(l("Couinaud Liver Segments (I–VIII)", "Segmentación hepática de Couinaud (I–VIII)"));
        ui.label(
            egui::RichText::new("Couinaud 1957; Bismuth 1982; ACR LI-RADS v2018")
                .small()
                .color(theme::dim_text(ui)),
        );
        ui.add_space(6.0);

        ui.label(egui::RichText::new(l("Landmark helper (auto-selects segment):", "Asistente anatómico (selecciona segmento):")).strong());
        let mut landmarks_changed = false;
        ui.horizontal_wrapped(|ui| {
            landmarks_changed |= ui.checkbox(&mut self.guided.couinaud_caudate, l("Caudate lobe (I)", "Lóbulo caudado (I)")).changed();
            if !self.guided.couinaud_caudate {
                landmarks_changed |= ui.checkbox(&mut self.guided.couinaud_above_portal, l("Above portal bifurcation", "Sobre bifurcación portal")).changed();
                landmarks_changed |= ui.checkbox(&mut self.guided.couinaud_left_mhv, l("Left of MHV (Cantlie)", "Izq. de VHM (Cantlie)")).changed();
                if self.guided.couinaud_left_mhv {
                    landmarks_changed |= ui.checkbox(&mut self.guided.couinaud_lat_lhv, l("Lateral to LHV", "Lateral a VHI")).changed();
                } else {
                    landmarks_changed |= ui.checkbox(&mut self.guided.couinaud_post_rhv, l("Posterior to RHV", "Posterior a VHD")).changed();
                }
            }
        });
        if landmarks_changed {
            self.guided.couinaud_selected = classify_couinaud_segment(
                self.guided.couinaud_caudate,
                self.guided.couinaud_above_portal,
                self.guided.couinaud_left_mhv,
                self.guided.couinaud_lat_lhv,
                self.guided.couinaud_post_rhv,
            );
        }

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for seg in CouinaudSegment::ALL {
                let lbl = format!("Seg {}", seg.code());
                ui.selectable_value(&mut self.guided.couinaud_selected, seg, lbl);
            }
        });
        ui.label(
            egui::RichText::new(format!(
                "Segment {} — {} ({})",
                self.guided.couinaud_selected.code(),
                self.guided.couinaud_selected.anatomy_name(es),
                self.guided.couinaud_selected.lobe(es),
            ))
            .strong()
            .color(theme::accent_bright()),
        );

        ui.add_space(6.0);
        egui::Grid::new("guided_couinaud_grid").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
            ui.label(l("Lesion diameter (mm):", "Diámetro de lesión (mm):"));
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.guided.couinaud_diam_mm).range(1.0..=250.0).speed(0.5).suffix(" mm"));
                if ui.small_button(l("From last Length ROI", "De última longitud")).clicked()
                    && let Some(&last) = self.active_slice_length_mms().last()
                {
                    self.guided.couinaud_diam_mm = (last * 10.0).round() / 10.0;
                }
            });
            ui.end_row();

            ui.label(l("LI-RADS (optional):", "LI-RADS (opcional):"));
            ui.horizontal_wrapped(|ui| {
                for cat in LiRadsCategory::ALL {
                    ui.selectable_value(&mut self.guided.couinaud_lirads, cat, cat.code());
                }
            });
            ui.end_row();

            ui.label(l("Enhancement / notes:", "Realce / notas:"));
            ui.add(egui::TextEdit::singleline(&mut self.guided.couinaud_desc).desired_width(260.0));
            ui.end_row();
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button(l("+ Add liver lesion", "+ Añadir lesión hepática")).clicked() {
                self.guided.couinaud_lesions.push(LiverLesionEntry {
                    segment: self.guided.couinaud_selected,
                    diameter_mm: self.guided.couinaud_diam_mm,
                    description: self.guided.couinaud_desc.clone(),
                    lirads: self.guided.couinaud_lirads,
                });
                self.guided.couinaud_desc.clear();
            }
            if !self.guided.couinaud_lesions.is_empty() && ui.small_button(l("Clear", "Limpiar")).clicked() {
                self.guided.couinaud_lesions.clear();
            }
        });

        if !self.guided.couinaud_lesions.is_empty() {
            ui.add_space(6.0);
            let mut remove_idx: Option<usize> = None;
            for (i, les) in self.guided.couinaud_lesions.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.colored_label(
                        flag_color(ui, les.lirads.flag()),
                        format!(
                            "#{}: Seg {} · {:.1} mm {} {}",
                            i + 1,
                            les.segment.code(),
                            les.diameter_mm,
                            if les.lirads == LiRadsCategory::NotApplicable { "" } else { les.lirads.code() },
                            les.description
                        ),
                    );
                    if ui.small_button("✕").clicked() {
                        remove_idx = Some(i);
                    }
                });
            }
            if let Some(i) = remove_idx {
                self.guided.couinaud_lesions.remove(i);
            }
        }

        format_couinaud_report(&self.guided.couinaud_lesions, es)
    }

    fn draw_guided_dental(
        &mut self,
        ui: &mut egui::Ui,
        es: bool,
        run_dental_opg: &mut bool,
    ) -> Option<String> {
        ui.heading(l("Dental CBCT — Panoramic (OPG) & Implant Site", "CBCT Dental — Panorámica (OPG) e Implante"));
        ui.label(
            egui::RichText::new("ISO 3950 / FDI Tooth Numbering · Curved Arch OPG · Transaxial Cross-Section · IAN Canal Margin · MAR")
                .small()
                .color(theme::dim_text(ui)),
        );
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            if ui
                .button(l(
                    "Render Curved Panoramic + Cross-Section (Active 3D CBCT)",
                    "Generar panorámica curva + corte transversal (CBCT 3D activo)",
                ))
                .clicked()
            {
                *run_dental_opg = true;
            }
            ui.checkbox(&mut self.guided.dental_mar, l("Metal Artifact Reduction (MAR)", "Reducción de artefacto metálico (MAR)"));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(l("Arch radius:", "Radio arco:"));
            ui.add(egui::DragValue::new(&mut self.guided.dental_arch_radius_mm).range(15.0..=80.0).speed(0.5).suffix(" mm"));
            ui.label(l("Slab:", "Espesor:"));
            ui.add(egui::DragValue::new(&mut self.guided.dental_slab_mm).range(4.0..=35.0).speed(0.5).suffix(" mm"));
            ui.label(l("Cross-section pos:", "Pos. transversal:"));
            if ui.add(egui::Slider::new(&mut self.guided.dental_arch_pos, 0.0..=1.0).show_value(true)).changed()
                && self.guided.dental_opg_tex.is_some()
            {
                *run_dental_opg = true;
            }
        });
        if let Some(ref st) = self.guided.dental_status {
            ui.label(egui::RichText::new(st).small().color(theme::dim_text(ui)));
        }
        if let Some(ref opg_tex) = self.guided.dental_opg_tex {
            ui.horizontal(|ui| {
                ui.image((opg_tex.id(), egui::vec2(260.0, 130.0)));
                if let Some(ref xs_tex) = self.guided.dental_xs_tex {
                    ui.image((xs_tex.id(), egui::vec2(130.0, 130.0)));
                }
            });
        }
        ui.separator();

        // FDI tooth picker + IAN canal clearance calculator
        const FDI_PERMANENT: [u8; 32] = [
            18, 17, 16, 15, 14, 13, 12, 11, 21, 22, 23, 24, 25, 26, 27, 28,
            48, 47, 46, 45, 44, 43, 42, 41, 31, 32, 33, 34, 35, 36, 37, 38,
        ];
        egui::Grid::new("guided_dental_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            ui.label(l("FDI tooth site:", "Sitio dental FDI:"));
            let fdi_desc = fdi_tooth_info(self.guided.dental_fdi, es)
                .map(|(q, n)| format!("#{} — {} ({})", self.guided.dental_fdi, n, q))
                .unwrap_or_else(|| format!("#{}", self.guided.dental_fdi));
            egui::ComboBox::from_id_salt("guided_dental_fdi_combo")
                .selected_text(fdi_desc)
                .show_ui(ui, |ui| {
                    for code in FDI_PERMANENT {
                        if let Some((q, n)) = fdi_tooth_info(code, es) {
                            ui.selectable_value(&mut self.guided.dental_fdi, code, format!("#{code} · {n} ({q})"));
                        }
                    }
                });
            ui.end_row();

            ui.label(l("Ridge to IAN canal / sinus (mm):", "Reborde a conducto dentario / seno (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.dental_ridge_mm).range(1.0..=40.0).speed(0.1).fixed_decimals(1).suffix(" mm"));
            ui.end_row();

            ui.label(l("Buccolingual bone width (mm):", "Ancho óseo vestibulolingual (mm):"));
            ui.add(egui::DragValue::new(&mut self.guided.dental_width_mm).range(1.0..=30.0).speed(0.1).fixed_decimals(1).suffix(" mm"));
            ui.end_row();

            ui.label(l("Planned implant Ø × length (mm):", "Implante planificado Ø × largo (mm):"));
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut self.guided.dental_imp_diam_mm).range(2.0..=8.0).speed(0.1).fixed_decimals(1).suffix(" mm"));
                ui.label("×");
                ui.add(egui::DragValue::new(&mut self.guided.dental_imp_len_mm).range(4.0..=20.0).speed(0.2).fixed_decimals(1).suffix(" mm"));
            });
            ui.end_row();
        });

        ui.add_space(6.0);
        let res = assess_dental_implant_site(
            self.guided.dental_fdi,
            self.guided.dental_ridge_mm,
            self.guided.dental_width_mm,
            self.guided.dental_imp_len_mm,
            self.guided.dental_imp_diam_mm,
        )?;
        ui.colored_label(
            flag_color(ui, res.flag),
            egui::RichText::new(format!(
                "FDI #{}  |  IAN/Sinus clearance: {:+.1} mm  |  Width: {:.1} mm",
                res.fdi_code, res.clearance_to_canal_mm, res.available_width_mm
            ))
            .strong()
            .size(14.0),
        );
        let text = if es { res.summary_es } else { res.summary_en };
        ui.label(&text);
        Some(text)
    }

    fn compute_active_mammo_density_mask(&mut self, ctx: &egui::Context) {
        let Some(frame) = self.viewport_frame(self.active_viewport).cloned() else {
            self.guided.mammo_mask_status = Some(
                l("Open a mammogram image first.", "Abra primero una imagen de mamografía.").to_string(),
            );
            return;
        };
        let Pixels::Gray(ref vals) = frame.pixels else {
            self.guided.mammo_mask_status = Some(
                l("Active image must be grayscale.", "La imagen activa debe ser en escala de grises.").to_string(),
            );
            return;
        };
        let w = frame.width as usize;
        let h = frame.height as usize;
        let Some(mask) = compute_breast_density_mask(vals, w, h, frame.inverts, None) else {
            self.guided.mammo_mask_status = Some(
                l("Could not segment breast parenchyma on active image.", "No se pudo segmentar el parénquima mamario.").to_string(),
            );
            return;
        };
        let ci = egui::ColorImage::from_rgba_unmultiplied([w, h], &mask.blended_rgba);
        self.guided.mammo_mask_tex = Some(ctx.load_texture(
            "guided_mammo_density_mask",
            ci,
            egui::TextureOptions::LINEAR,
        ));
        self.guided.breast_density = match mask.estimate.birads_category {
            'A' => BreastDensity::A,
            'B' => BreastDensity::B,
            'C' => BreastDensity::C,
            _ => BreastDensity::D,
        };
        self.guided.mammo_mask_est = Some(mask.estimate);
        self.guided.mammo_mask_status = Some(crate::i18n::lf(
            "Segmented mammogram density mask: ACR {cat} ({pct}%).",
            "Máscara de densidad mamográfica: ACR {cat} ({pct}%).",
            &[
                ("cat", &mask.estimate.birads_category),
                ("pct", &format!("{:.1}", mask.estimate.dense_percent)),
            ],
        ));
    }

    fn compute_active_nm_geomean(&mut self, ctx: &egui::Context) {
        // Pair frame 0 (ANT) & frame 1 (POST) of the active series, or active viewport + viewport 1.
        let pair: Option<(std::sync::Arc<crate::frame::Frame>, std::sync::Arc<crate::frame::Frame>)> = (|| {
            if let Some((si, ri)) = self.viewports[self.active_viewport].selected
                && let Some(se) = self.study_at(si).and_then(|s| s.series.get(ri))
                && se.slices.len() >= 2
            {
                let a = std::sync::Arc::new(crate::frame::load_frame(&se.slices[0].path, se.slices[0].frame).ok()?);
                let b = std::sync::Arc::new(crate::frame::load_frame(&se.slices[1].path, se.slices[1].frame).ok()?);
                return Some((a, b));
            }
            if self.tiling.cell_count() >= 2
                && let (Some(a), Some(b)) = (self.viewport_frame(0).cloned(), self.viewport_frame(1).cloned())
            {
                return Some((a, b));
            }
            None
        })();
        let Some((ant_f, post_f)) = pair else {
            self.guided.nm_gm_status = Some(
                l(
                    "Need at least 2 conjugate views (ANT + POST frames in series or in viewports 1 & 2).",
                    "Se necesitan al menos 2 proyecciones conjugadas (ANT + POST en la serie o en visores 1 y 2).",
                )
                .to_string(),
            );
            return;
        };
        let (w, h) = (ant_f.width as usize, ant_f.height as usize);
        if post_f.width as usize != w || post_f.height as usize != h {
            self.guided.nm_gm_status = Some(
                l("ANT and POST image dimensions do not match.", "Las dimensiones de ANT y POST no coinciden.").to_string(),
            );
            return;
        }
        let (Pixels::Gray(ant), Pixels::Gray(post)) = (&ant_f.pixels, &post_f.pixels) else {
            return;
        };
        let Some(gm) = compute_geometric_mean_image(ant, post, w, h, self.guided.nm_gm_flip_post) else {
            return;
        };
        let max_v = gm.iter().copied().fold(1.0f32, f32::max);
        let mut rgba = vec![0u8; w * h * 4];
        for (i, &v) in gm.iter().enumerate() {
            let g = ((v / max_v).clamp(0.0, 1.0) * 255.0).round() as u8;
            rgba[i * 4..i * 4 + 4].copy_from_slice(&[g, g, g, 255]);
        }
        let ci = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
        self.guided.nm_gm_tex = Some(ctx.load_texture("guided_nm_geomean", ci, egui::TextureOptions::LINEAR));
        self.guided.nm_gm_status = Some(crate::i18n::lf(
            "Synthesized Geometric Mean image ({w}×{h}).",
            "Imagen de media geométrica sintetizada ({w}×{h}).",
            &[("w", &w), ("h", &h)],
        ));
    }

    fn compute_active_mr_perfusion_map(&mut self, ctx: &egui::Context) {
        let Some((si, ri)) = self.viewports[self.active_viewport].selected else {
            self.guided.mr_perf_status = Some(
                l("Open a dynamic perfusion MR series first.", "Abra primero una serie dinámica de perfusión RM.").to_string(),
            );
            return;
        };
        let Some(se) = self.study_at(si).and_then(|s| s.series.get(ri)).cloned() else {
            return;
        };
        if se.slices.len() < 4 {
            self.guided.mr_perf_status = Some(
                l("Need at least 4 dynamic timepoints.", "Se necesitan al menos 4 tiempos dinámicos.").to_string(),
            );
            return;
        }
        let n_take = se.slices.len().min(30);
        let mut bufs: Vec<(f64, Vec<f32>)> = Vec::new();
        let mut dims: Option<(usize, usize)> = None;
        for (k, sl) in se.slices.iter().take(n_take).enumerate() {
            if let Ok(fr) = crate::frame::load_frame(&sl.path, sl.frame)
                && let Pixels::Gray(vals) = fr.pixels
            {
                let d = (fr.width as usize, fr.height as usize);
                if *dims.get_or_insert(d) == d {
                    bufs.push((k as f64 * 1.5, vals));
                }
            }
        }
        let Some((w, h)) = dims else { return };
        let refs: Vec<(f64, &[f32])> = bufs.iter().map(|(t, v)| (*t, v.as_slice())).collect();
        let Some(maps) = compute_dsc_perfusion_pixel_maps(w, h, &refs, 35.0, 2) else {
            self.guided.mr_perf_status = Some(
                l("Could not compute rCBV map.", "No se pudo calcular el mapa rCBV.").to_string(),
            );
            return;
        };
        let ci = egui::ColorImage::from_rgba_unmultiplied([w, h], &maps.rcbv_rgba);
        self.guided.mr_perf_tex = Some(ctx.load_texture("guided_mr_perf_rcbv", ci, egui::TextureOptions::LINEAR));
        self.guided.mr_perf_status = Some(crate::i18n::lf(
            "Computed pixel-wise rCBV map across {n} frames (mean MTT {mtt} s).",
            "Mapa rCBV calculado en {n} cuadros (MTT medio {mtt} s).",
            &[("n", &refs.len()), ("mtt", &format!("{:.1}", maps.mean_mtt_s))],
        ));
    }

    fn compute_active_dental_opg(&mut self, ctx: &egui::Context) {
        let Some((si, ri)) = self.viewports[self.active_viewport].selected else {
            self.guided.dental_status = Some(
                l("Open a 3D Dental CBCT volume first.", "Abra primero un volumen CBCT dental 3D.").to_string(),
            );
            return;
        };
        let Some(vol) = self.volumes.get(&(si, ri)).cloned() else {
            self.guided.dental_status = Some(
                l("3D volume is still building — try again in a moment.", "El volumen 3D aún se está construyendo; intente de nuevo en un momento.").to_string(),
            );
            return;
        };
        let Some(opg) = render_dental_panoramic(
            &vol,
            self.guided.dental_arch_radius_mm,
            self.guided.dental_slab_mm,
            self.guided.dental_mar,
        ) else {
            return;
        };
        let opg_ci = egui::ColorImage::from_rgba_unmultiplied([opg.width, opg.height], &opg.preview_rgba);
        self.guided.dental_opg_tex = Some(ctx.load_texture("guided_dental_opg", opg_ci, egui::TextureOptions::LINEAR));
        if let Some(xs) = render_dental_cross_section(&vol, self.guided.dental_arch_radius_mm, self.guided.dental_arch_pos, 32.0) {
            let xs_ci = egui::ColorImage::from_rgba_unmultiplied([xs.width, xs.height], &xs.preview_rgba);
            self.guided.dental_xs_tex = Some(ctx.load_texture("guided_dental_xs", xs_ci, egui::TextureOptions::LINEAR));
        }
        self.guided.dental_status = Some(crate::i18n::lf(
            "Rendered Curved Panoramic OPG ({w}×{h}) + perpendicular cross-section.",
            "Panorámica curva OPG ({w}×{h}) + corte transversal generados.",
            &[("w", &opg.width), ("h", &opg.height)],
        ));
    }

    fn draw_guided_dual_energy(
        &mut self,
        ui: &mut egui::Ui,
        run_dual_energy: &mut bool,
    ) -> Option<String> {
        use crate::imaging::dual_energy::{
            SpectralMapMode, detect_dual_energy_pair, format_spectral_report,
        };

        ui.heading(l(
            "Dual-Energy / Spectral CT Toolkit (Beta)",
            "Kit TC Dual / Espectral (Beta)",
        ));
        ui.small(l(
            "Two-material spectral CT decomposition from paired Low-kVp and High-kVp series: Virtual Monoenergetic (40–190 keV), Virtual Non-Contrast (VNC), Iodine concentration (mg/mL), and Uric Acid vs. Calcium differentiation.",
            "Descomposición espectral TC de dos materiales a partir de series emparejadas de bajo y alto kVp: Monoenergética virtual (40–190 keV), Sin contraste virtual (VNC), concentración de Yodo (mg/mL) y diferenciación Ácido Úrico vs. Calcio.",
        ));
        ui.add_space(6.0);

        // Gather CT series in the active study.
        let ct_series: Vec<(usize, String, usize)> = self
            .viewports[self.active_viewport]
            .selected
            .and_then(|(si, _)| self.study_at(si))
            .map(|st| {
                // Auto-detect pair once if nothing selected yet.
                let detected = detect_dual_energy_pair(st);
                let list: Vec<(usize, String, usize)> = st
                    .series
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.modality.eq_ignore_ascii_case("CT") && !s.slices.is_empty())
                    .map(|(ri, s)| {
                        (
                            ri,
                            format!(
                                "#{} {} ({} sl)",
                                s.number,
                                if s.description.is_empty() {
                                    "CT"
                                } else {
                                    &s.description
                                },
                                s.slices.len()
                            ),
                            s.slices.len(),
                        )
                    })
                    .collect();
                (detected, list)
            })
            .map(|(detected, list)| {
                if self.guided.de_low_series.is_none() && self.guided.de_high_series.is_none() {
                    if let Some(pair) = detected {
                        self.guided.de_low_series = Some(pair.low_series_idx);
                        self.guided.de_high_series = Some(pair.high_series_idx);
                        self.guided.de_cfg.low_kvp = pair.low_kvp;
                        self.guided.de_cfg.high_kvp = pair.high_kvp;
                    } else if list.len() >= 2 {
                        self.guided.de_low_series = Some(list[0].0);
                        self.guided.de_high_series = Some(list[1].0);
                    }
                }
                list
            })
            .unwrap_or_default();

        let mut recompute = false;
        if ct_series.len() < 2 {
            ui.colored_label(
                theme::warn_color(ui),
                l(
                    "Open a Dual-Energy CT study with at least two CT series (Low kVp + High kVp) to run spectral decomposition.",
                    "Abra un estudio de TC Dual con al menos dos series TC (bajo kVp + alto kVp) para ejecutar la descomposición espectral.",
                ),
            );
        } else {
            let label_for = |sel: Option<usize>| -> String {
                sel.and_then(|ri| ct_series.iter().find(|(i, _, _)| *i == ri))
                    .map(|(_, lbl, _)| lbl.clone())
                    .unwrap_or_else(|| l("Select series…", "Seleccionar serie…").to_string())
            };
            ui.horizontal(|ui| {
                ui.label(l("Low kVp series:", "Serie bajo kVp:"));
                egui::ComboBox::from_id_salt("de_low_series")
                    .selected_text(label_for(self.guided.de_low_series))
                    .width(210.0)
                    .show_ui(ui, |ui| {
                        for (ri, lbl, _) in &ct_series {
                            if ui
                                .selectable_value(&mut self.guided.de_low_series, Some(*ri), lbl)
                                .changed()
                            {
                                recompute = true;
                            }
                        }
                    });
                ui.add(
                    egui::DragValue::new(&mut self.guided.de_cfg.low_kvp)
                        .range(60.0..=110.0)
                        .suffix(" kVp"),
                );
            });
            ui.horizontal(|ui| {
                ui.label(l("High kVp series:", "Serie alto kVp:"));
                egui::ComboBox::from_id_salt("de_high_series")
                    .selected_text(label_for(self.guided.de_high_series))
                    .width(210.0)
                    .show_ui(ui, |ui| {
                        for (ri, lbl, _) in &ct_series {
                            if ui
                                .selectable_value(&mut self.guided.de_high_series, Some(*ri), lbl)
                                .changed()
                            {
                                recompute = true;
                            }
                        }
                    });
                ui.add(
                    egui::DragValue::new(&mut self.guided.de_cfg.high_kvp)
                        .range(120.0..=160.0)
                        .suffix(" kVp"),
                );
            });
        }

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for mode in SpectralMapMode::ALL {
                if ui
                    .selectable_label(self.guided.de_mode == mode, mode.label())
                    .clicked()
                {
                    self.guided.de_mode = mode;
                    recompute = true;
                }
            }
        });

        ui.add_space(4.0);
        match self.guided.de_mode {
            SpectralMapMode::VirtualMonoenergetic => {
                ui.horizontal(|ui| {
                    ui.label(l("Photon energy:", "Energía fotónica:"));
                    if ui
                        .add(
                            egui::Slider::new(&mut self.guided.de_cfg.vmi_kev, 40.0..=190.0)
                                .suffix(" keV"),
                        )
                        .changed()
                    {
                        recompute = true;
                    }
                });
                ui.horizontal(|ui| {
                    for (lbl, kev) in [
                        ("45 keV (Angio+)", 45.0),
                        ("55 keV (Contrast)", 55.0),
                        ("70 keV (120 kVp eq)", 70.0),
                        ("120 keV (MAR)", 120.0),
                        ("160 keV (Metal)", 160.0),
                    ] {
                        if ui.small_button(lbl).clicked() {
                            self.guided.de_cfg.vmi_kev = kev;
                            recompute = true;
                        }
                    }
                });
            }
            SpectralMapMode::VirtualNonContrast => {
                ui.small(l(
                    "Subtracts positive iodinated contrast while preserving baseline soft-tissue and fat HU.",
                    "Sustrae el contraste yodado positivo conservando las UH basales de tejido blando y grasa.",
                ));
            }
            SpectralMapMode::IodineOverlay => {
                ui.horizontal(|ui| {
                    ui.label(l("Iodine threshold:", "Umbral de yodo:"));
                    if ui
                        .add(
                            egui::Slider::new(
                                &mut self.guided.de_cfg.iodine_threshold_mg_ml,
                                0.2..=4.0,
                            )
                            .suffix(" mg/mL"),
                        )
                        .changed()
                    {
                        recompute = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(l("Max scale:", "Escala máx.:"));
                    if ui
                        .add(
                            egui::Slider::new(
                                &mut self.guided.de_cfg.iodine_max_mg_ml,
                                3.0..=25.0,
                            )
                            .suffix(" mg/mL"),
                        )
                        .changed()
                    {
                        recompute = true;
                    }
                });
            }
            SpectralMapMode::StoneGoutDiff => {
                ui.horizontal(|ui| {
                    ui.label(l("Density threshold:", "Umbral densidad:"));
                    if ui
                        .add(
                            egui::Slider::new(
                                &mut self.guided.de_cfg.stone_threshold_hu,
                                100.0..=400.0,
                            )
                            .suffix(" HU"),
                        )
                        .changed()
                    {
                        recompute = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(l("Uric Acid / Calcium cutoff:", "Corte Ácido Úrico / Calcio:"));
                    if ui
                        .add(egui::Slider::new(
                            &mut self.guided.de_cfg.uric_acid_ratio_cutoff,
                            1.05..=1.45,
                        ))
                        .changed()
                    {
                        recompute = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(245, 55, 130),
                        l("■ Magenta = Uric Acid", "■ Magenta = Ácido Úrico"),
                    );
                    ui.colored_label(
                        egui::Color32::from_rgb(45, 195, 255),
                        l("■ Cyan = Calcium", "■ Cian = Calcio"),
                    );
                });
            }
        }

        ui.horizontal(|ui| {
            ui.label(l("Window L / W:", "Ventana L / W:"));
            recompute |= ui
                .add(egui::DragValue::new(&mut self.guided.de_cfg.window_level).prefix("L "))
                .changed();
            recompute |= ui
                .add(
                    egui::DragValue::new(&mut self.guided.de_cfg.window_width)
                        .range(10.0..=4000.0)
                        .prefix("W "),
                )
                .changed();
            if ui
                .button(l(
                    "Compute Spectral Map on Active Slice",
                    "Calcular Mapa Espectral en Corte Activo",
                ))
                .clicked()
            {
                recompute = true;
            }
        });

        if recompute && ct_series.len() >= 2 {
            *run_dual_energy = true;
        }

        if let Some(ref st) = self.guided.de_status {
            ui.small(st);
        }
        if let Some(ref tex) = self.guided.de_tex {
            ui.add_space(4.0);
            let max_side = 320.0;
            let sz = tex.size_vec2();
            let scale = (max_side / sz.x.max(sz.y).max(1.0)).min(1.0);
            ui.image((tex.id(), sz * scale));
        }

        if let Some(ref res) = self.guided.de_last_result {
            ui.add_space(6.0);
            ui.label(format!(
                "VMI ({:.0} keV): {:.1} HU  ·  VNC: {:.1} HU",
                self.guided.de_cfg.vmi_kev, res.mean_vmi_hu, res.mean_vnc_hu
            ));
            ui.label(format!(
                "Iodine: mean {:.2} mg/mL · peak {:.2} mg/mL ({} px)",
                res.mean_iodine_mg_ml, res.max_iodine_mg_ml, res.iodine_pixel_count
            ));
            if let Some(r) = res.mean_stone_de_ratio {
                ui.label(format!(
                    "Dense structures: DE ratio {:.2} · Uric acid {} px · Calcium {} px",
                    r, res.uric_acid_pixels, res.calcium_pixels
                ));
            }
            return Some(format_spectral_report(&self.guided.de_cfg, res));
        }
        None
    }

    fn compute_active_dual_energy(&mut self, ctx: &egui::Context) {
        let Some((si, active_ri)) = self.viewports[self.active_viewport].selected else {
            self.guided.de_status = Some(
                l("Open a Dual-Energy CT study first.", "Abra primero un estudio de TC Dual.")
                    .to_string(),
            );
            return;
        };
        let (Some(low_ri), Some(high_ri)) =
            (self.guided.de_low_series, self.guided.de_high_series)
        else {
            self.guided.de_status = Some(
                l(
                    "Select both Low-kVp and High-kVp CT series.",
                    "Seleccione las series TC de bajo y alto kVp.",
                )
                .to_string(),
            );
            return;
        };
        if low_ri == high_ri {
            self.guided.de_status = Some(
                l(
                    "Choose two different CT series (Low kVp and High kVp).",
                    "Elija dos series TC diferentes (bajo kVp y alto kVp).",
                )
                .to_string(),
            );
            return;
        }
        let Some((low_slice_ref, high_slice_ref)) = self.study_at(si).and_then(|st| {
            let low_s = st.series.get(low_ri)?;
            let high_s = st.series.get(high_ri)?;
            if low_s.slices.is_empty() || high_s.slices.is_empty() {
                return None;
            }
            let active_len = st
                .series
                .get(active_ri)
                .map(|s| s.slices.len().max(1))
                .unwrap_or(1);
            let frac = (self.viewports[self.active_viewport].slice as f64)
                / (active_len.saturating_sub(1).max(1) as f64);
            let low_idx = ((frac * (low_s.slices.len().saturating_sub(1) as f64)).round() as usize)
                .min(low_s.slices.len() - 1);
            let high_idx = ((frac * (high_s.slices.len().saturating_sub(1) as f64)).round()
                as usize)
                .min(high_s.slices.len() - 1);
            Some((low_s.slices[low_idx].clone(), high_s.slices[high_idx].clone()))
        }) else {
            return;
        };

        let (Ok(fr_low), Ok(fr_high)) = (
            crate::frame::load_frame(&low_slice_ref.path, low_slice_ref.frame),
            crate::frame::load_frame(&high_slice_ref.path, high_slice_ref.frame),
        ) else {
            self.guided.de_status = Some(
                l(
                    "Could not decode one of the paired CT slices.",
                    "No se pudo decodificar uno de los cortes TC emparejados.",
                )
                .to_string(),
            );
            return;
        };
        let (Pixels::Gray(vals_low), Pixels::Gray(vals_high)) = (&fr_low.pixels, &fr_high.pixels)
        else {
            self.guided.de_status = Some(
                l(
                    "Dual-Energy CT requires grayscale HU slices.",
                    "La TC Dual requiere cortes en escala de grises (UH).",
                )
                .to_string(),
            );
            return;
        };
        if fr_low.width != fr_high.width || fr_low.height != fr_high.height {
            self.guided.de_status = Some(crate::i18n::lf(
                "Matrix size mismatch ({w1}×{h1} vs {w2}×{h2}) — select co-registered series.",
                "Tamaño de matriz distinto ({w1}×{h1} vs {w2}×{h2}): seleccione series co-registradas.",
                &[
                    ("w1", &fr_low.width),
                    ("h1", &fr_low.height),
                    ("w2", &fr_high.width),
                    ("h2", &fr_high.height),
                ],
            ));
            return;
        }
        let w = fr_low.width as usize;
        let h = fr_low.height as usize;
        let res = crate::imaging::dual_energy::compute_dual_energy_slice(
            vals_low,
            vals_high,
            w,
            h,
            self.guided.de_mode,
            &self.guided.de_cfg,
        );
        let ci = egui::ColorImage::from_rgba_unmultiplied([res.width, res.height], &res.rgba);
        self.guided.de_tex =
            Some(ctx.load_texture("guided_dual_energy", ci, egui::TextureOptions::LINEAR));
        self.guided.de_status = Some(crate::i18n::lf(
            "Computed {mode} ({w}×{h}).",
            "{mode} calculado ({w}×{h}).",
            &[("mode", &self.guided.de_mode.label()), ("w", &w), ("h", &h)],
        ));
        self.guided.de_last_result = Some(res);
    }
}
